use super::*;
use openmis_compatibility::openbis_7_0::{
    access::AccessDirectory, afs::AfsOwnerReader, storage::StorageError,
};
use sqlx::postgres::PgPoolOptions;
use std::time::Duration;

#[tokio::test]
async fn catalog_reads_never_register_lock_or_reconstruct_native_locations() {
    let f = fixture::fixture().await;
    let id: String = sqlx::query_scalar("SELECT s.perm_id FROM samples_all s JOIN sample_types t ON t.id=s.saty_id WHERE s.space_id IS NOT NULL AND s.expe_id IS NULL AND s.del_id IS NULL AND NOT s.frozen AND NOT t.is_managed_internally AND s.immutable_data_timestamp IS NULL AND NOT EXISTS(SELECT 1 FROM data_all d WHERE d.code=s.perm_id) ORDER BY s.id LIMIT 1").fetch_one(&f.native).await.unwrap();
    let uuid: String = sqlx::query_scalar("SELECT uuid FROM data_stores WHERE code='AFS'")
        .fetch_one(&f.native)
        .await
        .unwrap();
    let bindings = StoreBindings::new(vec![StoreBinding {
        code: "AFS".into(),
        uuid: uuid.clone(),
        shares: vec![ShareBinding {
            id: "1".into(),
            resource: "afs-fixture".into(),
            relative_prefix: "share ü".into(),
        }],
    }])
    .unwrap();
    let read_pool = PgPoolOptions::new()
        .max_connections(2)
        .after_connect(|c, _| {
            Box::pin(async move {
                sqlx::query("SET default_transaction_read_only=on")
                    .execute(c)
                    .await?;
                Ok(())
            })
        })
        .connect_with((*f.native.connect_options()).clone())
        .await
        .unwrap();
    let reader = AfsOwnerReader::new(
        read_pool.clone(),
        AccessDirectory::new(read_pool.clone(), true),
        bindings.clone(),
        65536,
        Duration::from_secs(2),
    )
    .unwrap();
    let owner = Owner {
        kind: RecordClass::Object,
        id: id.clone(),
    };
    let now = chrono::Utc::now().timestamp();
    let before: Value =
        sqlx::query_scalar("SELECT to_jsonb(s) FROM samples_all s WHERE perm_id=$1")
            .bind(&id)
            .fetch_one(&f.native)
            .await
            .unwrap();
    let sequence: i64 = sqlx::query_scalar("SELECT last_value FROM data_id_seq")
        .fetch_one(&f.native)
        .await
        .unwrap();
    let empty = reader
        .observe(&f.actor, now, &owner)
        .await
        .unwrap()
        .unwrap();
    assert!(empty.location.is_none());
    assert_eq!(
        reader.observe(&f.actor, now, &owner).await.unwrap(),
        Some(empty.clone())
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT last_value FROM data_id_seq")
            .fetch_one(&f.native)
            .await
            .unwrap(),
        sequence
    );
    assert_eq!(
        sqlx::query_scalar::<_, Value>("SELECT to_jsonb(s) FROM samples_all s WHERE perm_id=$1")
            .bind(&id)
            .fetch_one(&f.native)
            .await
            .unwrap(),
        before
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM data_all WHERE code=$1")
            .bind(&id)
            .fetch_one(&f.native)
            .await
            .unwrap(),
        0
    );
    let mut tx = f.native.begin().await.unwrap();
    let mut plan = writer(&f)
        .await
        .prepare_in(&mut tx, &f.actor, owner.clone(), AfsAccess::Write)
        .await
        .unwrap();
    assert_eq!(plan.observation_revision().unwrap(), empty.revision);
    plan.apply_in(&mut tx).await.unwrap();
    plan.recheck_in(&mut tx, &f.access).await.unwrap();
    let verification = plan.verification().unwrap();
    tx.commit().await.unwrap();
    let mut verified = read_pool.begin().await.unwrap();
    assert!(verification.verify_in(&mut verified, true).await.unwrap());
    assert!(!verification.verify_in(&mut verified, false).await.unwrap());
    verified.commit().await.unwrap();
    let mut corrupt = f.native.begin().await.unwrap();
    sqlx::query("UPDATE data_set_relationships_history SET pers_id_author=$2 WHERE main_data_id=(SELECT id FROM data_all WHERE code=$1)")
        .bind(&id).bind(f.observer.parse::<i64>().unwrap()).execute(&mut *corrupt).await.unwrap();
    assert!(!verification.verify_in(&mut corrupt, true).await.unwrap());
    corrupt.rollback().await.unwrap();
    // Historical/custom sharding is legitimate; existing bytes follow the
    // stored catalog path, never a freshly calculated owner hash.
    let custom = format!("{uuid}/historical ü/custom/{id}");
    sqlx::query(
        "UPDATE external_data SET location=$2 WHERE id=(SELECT id FROM data_all WHERE code=$1)",
    )
    .bind(&id)
    .bind(&custom)
    .execute(&f.native)
    .await
    .unwrap();
    sqlx::query("UPDATE samples_all SET immutable_data_timestamp=clock_timestamp(),frozen=true,frozen_for_data=true WHERE perm_id=$1").bind(&id).execute(&f.native).await.unwrap();
    let mut locked = f.native.begin().await.unwrap();
    sqlx::query("SELECT id FROM data_all WHERE code=$1 FOR UPDATE")
        .bind(&id)
        .fetch_one(&mut *locked)
        .await
        .unwrap();
    sqlx::query(
        "SELECT id FROM external_data WHERE id=(SELECT id FROM data_all WHERE code=$1) FOR UPDATE",
    )
    .bind(&id)
    .fetch_one(&mut *locked)
    .await
    .unwrap();
    let observed = reader
        .observe(&f.actor, now, &owner)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        observed.location.as_ref().unwrap().relative_directory,
        format!("share ü/{custom}")
    );
    assert_ne!(observed.revision, empty.revision);
    assert_eq!(
        writer(&f).await.location_for(&observed).unwrap(),
        observed.location.clone().unwrap()
    );
    assert_eq!(
        reader.observe(&f.actor, now, &owner).await.unwrap(),
        Some(observed)
    );
    locked.rollback().await.unwrap();
    let small = AfsOwnerReader::new(
        read_pool.clone(),
        f.access.clone(),
        bindings,
        1024,
        Duration::from_secs(2),
    )
    .unwrap();
    assert!(matches!(
        small.observe(&f.actor, now, &owner).await,
        Err(StorageError::Capacity)
    ));
    sqlx::query("UPDATE persons SET is_active=false WHERE id::text=$1")
        .bind(&f.observer)
        .execute(&f.native)
        .await
        .unwrap();
    assert!(
        reader
            .observe(&f.observer, now, &owner)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        reader
            .observe(
                &f.actor,
                now,
                &Owner {
                    id: "nonexistent-afs-owner".into(),
                    ..owner.clone()
                }
            )
            .await
            .unwrap()
            .is_none()
    );
    sqlx::query("UPDATE external_data SET share_id='unconfigured' WHERE id=(SELECT id FROM data_all WHERE code=$1)").bind(&id).execute(&f.native).await.unwrap();
    assert!(matches!(
        reader.observe(&f.actor, now, &owner).await,
        Err(StorageError::Unsupported)
    ));
    read_pool.close().await;
    f.close().await;
}
