#[path = "../support/native_read_gate.rs"]
mod support;
use openmis_compatibility::openbis_7_0::{
    access::AccessDirectory,
    lifecycle::{LifecycleCommand, LifecycleWriter},
    mutations::MutationError,
    records::{ReadSettings, RecordKind, RecordReader},
};
use openmis_domain::entities::lifecycle::DeletionReason;
use serde_json::Value;
use sqlx::{
    ConnectOptions, PgPool,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::{sync::Arc, time::Duration};
use support::{Barrier, Gate};

fn reader(pool: &PgPool) -> RecordReader<Barrier> {
    RecordReader::new(
        pool.clone(),
        AccessDirectory::new(pool.clone(), true),
        Barrier(Arc::new(Gate::default())),
        ReadSettings {
            max_page_size: 256,
            max_scan: 4096,
            max_native_bytes: 8_388_608,
            deadline: Duration::from_secs(5),
        },
    )
    .unwrap()
}
#[tokio::test]
async fn native_trash_is_transaction_bound_preserves_properties_and_does_not_touch_file_locations()
{
    let pool = PgPoolOptions::new()
        .max_connections(3)
        .connect_with(
            std::env::var("OPENMIS_NATIVE_MAIN_URL")
                .expect("Explicit restored native copy required")
                .parse::<PgConnectOptions>()
                .unwrap()
                .disable_statement_logging(),
        )
        .await
        .unwrap();
    let access = AccessDirectory::new(pool.clone(), true);
    let actor = access
        .by_name("fixture_admin")
        .await
        .unwrap()
        .unwrap()
        .identity
        .id;
    let (key,id):(i64,String)=sqlx::query_as("SELECT d.id,d.code FROM data_all d JOIN data_set_types t ON t.id=d.dsty_id WHERE d.data_set_kind='CONTAINER' AND d.del_id IS NULL AND NOT t.is_managed_internally ORDER BY d.id LIMIT 1").fetch_one(&pool).await.unwrap();
    let original: Value = sqlx::query_scalar("SELECT to_jsonb(d) FROM data_all d WHERE id=$1")
        .bind(key)
        .fetch_one(&pool)
        .await
        .unwrap();
    let files: Vec<Value> =
        sqlx::query_scalar("SELECT to_jsonb(e) FROM external_data e ORDER BY id")
            .fetch_all(&pool)
            .await
            .unwrap();
    let values: Vec<Value> =
        sqlx::query_scalar("SELECT to_jsonb(p) FROM data_set_properties p ORDER BY id")
            .fetch_all(&pool)
            .await
            .unwrap();
    let etag = reader(&pool)
        .detail(&actor, 0, RecordKind::Datasets, &id)
        .await
        .unwrap()
        .revision()
        .to_owned();
    let command = LifecycleCommand::Delete {
        kind: RecordKind::Datasets,
        id: id.clone(),
        expected_revision: etag.clone(),
        reason: DeletionReason::parse(Some(String::new())).unwrap(),
    };
    let writer = LifecycleWriter::new(access.clone(), reader(&pool));
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SAVEPOINT before_lifecycle")
        .execute(&mut *tx)
        .await
        .unwrap();
    let mut stale = writer
        .validate_in(&mut tx, &actor, command.clone())
        .await
        .unwrap();
    sqlx::query("ROLLBACK TO SAVEPOINT before_lifecycle")
        .execute(&mut *tx)
        .await
        .unwrap();
    assert!(matches!(
        stale.apply_in(&mut tx).await,
        Err(MutationError::Changed)
    ));
    let mut plan = writer
        .validate_in(&mut tx, &actor, command.clone())
        .await
        .unwrap();
    assert_eq!(plan.allocated_ids().len(), 1);
    assert!(
        plan.publication_scopes()
            .contains(&format!("record:datasets:{}:{}", id.len(), id))
    );
    let mut foreign = pool.begin().await.unwrap();
    assert!(matches!(
        plan.apply_in(&mut foreign).await,
        Err(MutationError::Changed)
    ));
    foreign.rollback().await.unwrap();
    plan.apply_in(&mut tx).await.unwrap();
    plan.recheck_in(&mut tx, &access).await.unwrap();
    assert!(matches!(
        plan.apply_in(&mut tx).await,
        Err(MutationError::Changed)
    ));
    let after: Value = sqlx::query_scalar("SELECT to_jsonb(d) FROM data_all d WHERE id=$1")
        .bind(key)
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(after["del_id"], after["orig_del"]);
    assert!(after["del_id"].as_i64().unwrap() > 0);
    for field in [
        "code",
        "version",
        "registration_timestamp",
        "pers_id_registerer",
        "expe_id",
        "samp_id",
    ] {
        assert_eq!(after[field], original[field], "{field}");
    }
    assert_eq!(
        after["pers_id_modifier"].as_i64().unwrap().to_string(),
        actor
    );
    let reason: String = sqlx::query_scalar("SELECT reason FROM deletions WHERE id=$1")
        .bind(after["del_id"].as_i64().unwrap())
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert!(reason.is_empty());
    let files_after: Vec<Value> =
        sqlx::query_scalar("SELECT to_jsonb(e) FROM external_data e ORDER BY id")
            .fetch_all(&mut *tx)
            .await
            .unwrap();
    assert_eq!(files, files_after);
    let values_after: Vec<Value> =
        sqlx::query_scalar("SELECT to_jsonb(p) FROM data_set_properties p ORDER BY id")
            .fetch_all(&mut *tx)
            .await
            .unwrap();
    assert_eq!(values, values_after);
    sqlx::query("UPDATE persons SET expiry_timestamp=clock_timestamp()-interval '1 second' WHERE id::text=$1").bind(&actor).execute(&mut *tx).await.unwrap();
    assert!(matches!(
        plan.recheck_in(&mut tx, &access).await,
        Err(MutationError::Forbidden)
    ));
    tx.rollback().await.unwrap();
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("UPDATE data_all SET frozen=true WHERE id=$1")
        .bind(key)
        .execute(&mut *tx)
        .await
        .unwrap();
    assert!(matches!(
        writer.validate_in(&mut tx, &actor, command.clone()).await,
        Err(MutationError::Protected)
    ));
    tx.rollback().await.unwrap();
    let physical:(i64,String)=sqlx::query_as("SELECT d.id,d.code FROM data_all d JOIN data_set_types t ON t.id=d.dsty_id WHERE d.data_set_kind='PHYSICAL' AND NOT t.is_managed_internally AND d.del_id IS NULL ORDER BY d.id LIMIT 1").fetch_one(&pool).await.unwrap();
    let physical_revision = reader(&pool)
        .detail(&actor, 0, RecordKind::Datasets, &physical.1)
        .await
        .unwrap()
        .revision()
        .to_owned();
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("UPDATE external_data SET status='BACKUP_PENDING' WHERE id=$1")
        .bind(physical.0)
        .execute(&mut *tx)
        .await
        .unwrap();
    let physical_delete = LifecycleCommand::Delete {
        kind: RecordKind::Datasets,
        id: physical.1.clone(),
        expected_revision: physical_revision.clone(),
        reason: DeletionReason::parse(Some("pending guard".into())).unwrap(),
    };
    assert!(matches!(
        writer.validate_in(&mut tx, &actor, physical_delete).await,
        Err(MutationError::Conflict)
    ));
    tx.rollback().await.unwrap();
    for action in [
        LifecycleCommand::Archive {
            id: physical.1.clone(),
            expected_revision: physical_revision.clone(),
        },
        LifecycleCommand::Unarchive {
            id: physical.1,
            expected_revision: physical_revision,
        },
    ] {
        let mut tx = pool.begin().await.unwrap();
        assert!(matches!(
            writer.validate_in(&mut tx, &actor, action).await,
            Err(MutationError::Unsupported)
        ));
        tx.rollback().await.unwrap();
    }
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("UPDATE data_all SET meta_data=jsonb_build_object('oversized',repeat('x',8388609)) WHERE id=$1").bind(key).execute(&mut *tx).await.unwrap();
    assert!(matches!(
        writer.validate_in(&mut tx, &actor, command).await,
        Err(MutationError::Unsupported)
    ));
    tx.rollback().await.unwrap();
    let final_row: Value = sqlx::query_scalar("SELECT to_jsonb(d) FROM data_all d WHERE id=$1")
        .bind(key)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(final_row, original);
    pool.close().await;
}
