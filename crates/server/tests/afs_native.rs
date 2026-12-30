//! Functional native catalog checks in a fresh restored copy, never the active
//! Java installation. Filesystem publication is covered by participant tests.
#[path = "model_activation/fixture.rs"]
#[allow(
    dead_code,
    reason = "Shared isolated native fixture also has model helpers."
)]
mod fixture;
#[path = "afs_native/reads.rs"]
mod reads;
use openmis_compatibility::openbis_7_0::{
    afs::{AfsAccess, AfsIncoming, AfsOwnerWriter},
    mutations::MutationError,
    storage::{ShareBinding, StoreBinding, StoreBindings},
};
use openmis_domain::{entities::mutations::RecordClass, files::Owner};
use serde_json::Value;

#[tokio::test]
async fn native_afs_registration_and_later_access_preserve_native_rows_and_current_rights() {
    let f = fixture::fixture().await;
    let id: String = sqlx::query_scalar("SELECT s.perm_id FROM samples_all s JOIN sample_types t ON t.id=s.saty_id WHERE s.space_id IS NOT NULL AND s.expe_id IS NULL AND s.del_id IS NULL AND NOT s.frozen AND NOT t.is_managed_internally AND s.immutable_data_timestamp IS NULL AND NOT EXISTS(SELECT 1 FROM data_all d WHERE d.code=s.perm_id) ORDER BY s.id LIMIT 1").fetch_one(&f.native).await.unwrap();
    let writer = writer(&f).await;
    let owner = Owner {
        kind: RecordClass::Object,
        id: id.clone(),
    };
    let mut tx = f.native.begin().await.unwrap();
    assert!(matches!(
        writer
            .prepare_in(&mut tx, &f.observer, owner.clone(), AfsAccess::Write)
            .await,
        Err(MutationError::Forbidden | MutationError::NotFound)
    ));
    let before: Value =
        sqlx::query_scalar("SELECT to_jsonb(s) FROM samples_all s WHERE perm_id=$1")
            .bind(&id)
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    let mut plan = writer
        .prepare_in(&mut tx, &f.actor, owner.clone(), AfsAccess::Write)
        .await
        .unwrap();
    assert!(plan.creates_dataset());
    assert_eq!(plan.location().resource, "afs-fixture");
    assert!(plan.location().relative_directory.starts_with("share ü/"));
    assert!(!plan.allocated_ids().is_empty());
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM data_all WHERE code=$1")
            .bind(&id)
            .fetch_one(&mut *tx)
            .await
            .unwrap(),
        0
    );
    let mut foreign = f.native.begin().await.unwrap();
    assert_eq!(
        plan.apply_in(&mut foreign).await,
        Err(MutationError::Changed)
    );
    foreign.rollback().await.unwrap();
    plan.apply_in(&mut tx).await.unwrap();
    plan.recheck_in(&mut tx, &f.access).await.unwrap();
    let verification = plan.verification().unwrap();
    assert!(verification.created_dataset());
    assert_eq!(verification.dataset_code(), id);
    assert!(verification.verify_in(&mut tx, true).await.unwrap());
    assert!(!verification.verify_in(&mut tx, false).await.unwrap());
    let verification: openmis_compatibility::openbis_7_0::afs::AfsOwnerVerification =
        serde_json::from_value(serde_json::to_value(verification).unwrap()).unwrap();
    let data: Value = sqlx::query_scalar("SELECT to_jsonb(d) FROM data_all d WHERE code=$1")
        .bind(&id)
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    let physical: Value = sqlx::query_scalar(
        "SELECT to_jsonb(e) FROM external_data e JOIN data_all d ON d.id=e.id WHERE d.code=$1",
    )
    .bind(&id)
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    assert_eq!(data["afs_data"], true);
    assert_eq!(data["data_set_kind"], "PHYSICAL");
    assert_eq!(data["pers_id_registerer"].to_string(), f.actor);
    assert_eq!(data["samp_id"], before["id"]);
    assert_eq!(physical["status"], "AVAILABLE");
    assert_eq!(physical["speed_hint"], -50);
    assert_eq!(physical["is_complete"], "U");
    assert_eq!(physical["storage_confirmation"], true);
    let after: Value = sqlx::query_scalar("SELECT to_jsonb(s) FROM samples_all s WHERE perm_id=$1")
        .bind(&id)
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(after["pers_id_modifier"].to_string(), f.actor);
    let history: Vec<Value> = sqlx::query_scalar("SELECT to_jsonb(h) FROM data_set_relationships_history h WHERE main_data_id=$1 ORDER BY id").bind(data["id"].as_i64().unwrap()).fetch_all(&mut *tx).await.unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0]["relation_type"], "OWNED");
    assert_eq!(history[0]["pers_id_author"].to_string(), f.actor);
    let mut existing = writer
        .prepare_in(&mut tx, &f.actor, owner.clone(), AfsAccess::Write)
        .await
        .unwrap();
    assert!(!existing.creates_dataset());
    assert!(existing.allocated_ids().is_empty());
    existing.apply_in(&mut tx).await.unwrap();
    existing.recheck_in(&mut tx, &f.access).await.unwrap();
    assert_eq!(
        sqlx::query_scalar::<_, Value>("SELECT to_jsonb(s) FROM samples_all s WHERE perm_id=$1")
            .bind(&id)
            .fetch_one(&mut *tx)
            .await
            .unwrap(),
        after
    );
    assert_eq!(
        sqlx::query_scalar::<_, Value>("SELECT to_jsonb(d) FROM data_all d WHERE code=$1")
            .bind(&id)
            .fetch_one(&mut *tx)
            .await
            .unwrap(),
        data
    );
    sqlx::query(
        "UPDATE samples_all SET immutable_data_timestamp=current_timestamp WHERE perm_id=$1",
    )
    .bind(&id)
    .execute(&mut *tx)
    .await
    .unwrap();
    assert_eq!(
        existing.recheck_in(&mut tx, &f.access).await,
        Err(MutationError::Protected)
    );
    assert!(matches!(
        writer
            .prepare_in(&mut tx, &f.actor, owner.clone(), AfsAccess::Write)
            .await,
        Err(MutationError::Protected)
    ));
    assert!(
        writer
            .prepare_in(&mut tx, &f.actor, owner, AfsAccess::Read)
            .await
            .is_ok()
    );
    tx.rollback().await.unwrap();
    let mut read = f.native.begin().await.unwrap();
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
        .execute(&mut *read)
        .await
        .unwrap();
    assert!(verification.verify_in(&mut read, false).await.unwrap());
    assert!(!verification.verify_in(&mut read, true).await.unwrap());
    read.commit().await.unwrap();
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM data_all WHERE code=$1")
            .bind(&id)
            .fetch_one(&f.native)
            .await
            .unwrap(),
        0
    );
    f.close().await;
}

async fn writer(f: &fixture::Fixture) -> AfsOwnerWriter {
    let (store, uuid): (String, String) =
        sqlx::query_as("SELECT code,uuid FROM data_stores WHERE code='AFS'")
            .fetch_one(&f.native)
            .await
            .unwrap();
    let bindings = StoreBindings::new(vec![StoreBinding {
        code: store.clone(),
        uuid: uuid.clone(),
        shares: vec![ShareBinding {
            id: "1".into(),
            resource: "afs-fixture".into(),
            relative_prefix: "share ü".into(),
        }],
    }])
    .unwrap();
    AfsOwnerWriter::new(
        f.access.clone(),
        bindings,
        AfsIncoming {
            store_code: store,
            store_uuid: uuid,
            share: "1".into(),
        },
    )
    .unwrap()
    .with_native_rules(
        openmis_compatibility::openbis_7_0::mutations::NativeMutationRules::from_native_settings(
            Some(true),
            Some(".*"),
        ),
    )
}

#[tokio::test]
async fn native_afs_owner_batches_allocate_once_and_recheck_shared_collection_state() {
    let f = fixture::fixture().await;
    let writer = writer(&f).await;
    let (object,collection):(String,String)=sqlx::query_as("SELECT s.perm_id,e.perm_id FROM samples_all s JOIN experiments_all e ON e.id=s.expe_id JOIN sample_types t ON t.id=s.saty_id WHERE s.del_id IS NULL AND e.del_id IS NULL AND NOT s.frozen AND NOT e.frozen AND NOT s.frozen_for_data AND NOT e.frozen_for_data AND s.immutable_data_timestamp IS NULL AND e.immutable_data_timestamp IS NULL AND NOT t.is_managed_internally AND NOT EXISTS(SELECT 1 FROM data_all d WHERE d.code IN(s.perm_id,e.perm_id)) ORDER BY s.id LIMIT 1").fetch_one(&f.native).await.unwrap();
    let source = Owner {
        kind: RecordClass::Object,
        id: object.clone(),
    };
    let destination = Owner {
        kind: RecordClass::Collection,
        id: collection.clone(),
    };
    for existing_source in [false, true] {
        let mut tx = f.native.begin().await.unwrap();
        if existing_source {
            let mut initial = writer
                .prepare_in(&mut tx, &f.actor, source.clone(), AfsAccess::Write)
                .await
                .unwrap();
            initial.apply_in(&mut tx).await.unwrap();
            initial.recheck_in(&mut tx, &f.access).await.unwrap();
        }
        let before: i64 = sqlx::query_scalar("SELECT count(*) FROM data_all")
            .fetch_one(&mut *tx)
            .await
            .unwrap();
        let mut batch = writer
            .prepare_batch_in(
                &mut tx,
                &f.actor,
                vec![
                    (
                        source.clone(),
                        if existing_source {
                            AfsAccess::Read
                        } else {
                            AfsAccess::Write
                        },
                    ),
                    (destination.clone(), AfsAccess::Write),
                ],
            )
            .await
            .unwrap();
        let allocated: std::collections::BTreeSet<_> = batch
            .owners()
            .iter()
            .flat_map(|p| p.allocated_ids())
            .collect();
        assert_eq!(allocated.len(), if existing_source { 1 } else { 2 });
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM data_all")
                .fetch_one(&mut *tx)
                .await
                .unwrap(),
            before
        );
        let mut foreign = f.native.begin().await.unwrap();
        assert_eq!(
            batch.apply_in(&mut foreign).await,
            Err(MutationError::Changed)
        );
        foreign.rollback().await.unwrap();
        batch.apply_in(&mut tx).await.unwrap();
        batch.recheck_in(&mut tx, &f.access).await.unwrap();
        assert_eq!(batch.apply_in(&mut tx).await, Err(MutationError::Changed));
        let rows: Vec<(i64, String)> =
            sqlx::query_as("SELECT id,code FROM data_all WHERE code=ANY($1) ORDER BY code")
                .bind(vec![&object, &collection])
                .fetch_all(&mut *tx)
                .await
                .unwrap();
        assert_eq!(rows.len(), 2);
        assert_ne!(rows[0].0, rows[1].0);
        sqlx::query("UPDATE experiments_all SET immutable_data_timestamp=clock_timestamp() WHERE perm_id=$1").bind(&collection).execute(&mut *tx).await.unwrap();
        assert!(batch.recheck_in(&mut tx, &f.access).await.is_err());
        tx.rollback().await.unwrap();
    }
    let mut tx = f.native.begin().await.unwrap();
    assert!(matches!(
        writer
            .prepare_batch_in(
                &mut tx,
                &f.actor,
                vec![
                    (source.clone(), AfsAccess::Write),
                    (source.clone(), AfsAccess::Read)
                ]
            )
            .await,
        Err(MutationError::Invalid)
    ));
    let mut batch = writer
        .prepare_batch_in(
            &mut tx,
            &f.actor,
            vec![(source, AfsAccess::Write), (destination, AfsAccess::Write)],
        )
        .await
        .unwrap();
    sqlx::query(
        "UPDATE experiments_all SET modification_timestamp=clock_timestamp() WHERE perm_id=$1",
    )
    .bind(&collection)
    .execute(&mut *tx)
    .await
    .unwrap();
    assert_eq!(batch.apply_in(&mut tx).await, Err(MutationError::Changed));
    tx.rollback().await.unwrap();
    f.close().await;
}

#[tokio::test]
async fn native_afs_collection_placement_and_attach_guards_match_owner_state() {
    let f = fixture::fixture().await;
    let writer = writer(&f).await;
    let (object,collection):(String,String)=sqlx::query_as("SELECT s.perm_id,e.perm_id FROM samples_all s JOIN experiments_all e ON e.id=s.expe_id JOIN sample_types t ON t.id=s.saty_id WHERE s.del_id IS NULL AND e.del_id IS NULL AND NOT s.frozen AND NOT e.frozen AND NOT s.frozen_for_data AND NOT e.frozen_for_data AND s.immutable_data_timestamp IS NULL AND e.immutable_data_timestamp IS NULL AND NOT t.is_managed_internally AND NOT EXISTS(SELECT 1 FROM data_all d WHERE d.code IN(s.perm_id,e.perm_id)) ORDER BY s.id LIMIT 1").fetch_one(&f.native).await.unwrap();
    for (kind, id) in [
        (RecordClass::Object, object.clone()),
        (RecordClass::Collection, collection.clone()),
    ] {
        let owner = Owner {
            kind,
            id: id.clone(),
        };
        let mut tx = f.native.begin().await.unwrap();
        assert!(matches!(
            writer
                .prepare_in(&mut tx, &f.actor, owner.clone(), AfsAccess::Read)
                .await,
            Err(MutationError::NotFound)
        ));
        sqlx::query("UPDATE experiments_all SET frozen=true,frozen_for_data=true WHERE perm_id=$1")
            .bind(&collection)
            .execute(&mut *tx)
            .await
            .unwrap();
        let observed: (i64, Option<i64>, bool) = sqlx::query_as("SELECT e.id,s.expe_id,e.frozen_for_data FROM experiments_all e CROSS JOIN samples_all s WHERE e.perm_id=$1 AND s.perm_id=$2").bind(&collection).bind(&object).fetch_one(&mut *tx).await.unwrap();
        assert_eq!(observed.1, Some(observed.0));
        assert!(observed.2);
        let attempted = writer
            .prepare_in(&mut tx, &f.actor, owner.clone(), AfsAccess::Write)
            .await;
        let blocked = attempted.err();
        assert_eq!(blocked, Some(MutationError::Protected), "{kind:?}");
        sqlx::query(
            "UPDATE experiments_all SET frozen=false,frozen_for_data=false WHERE perm_id=$1",
        )
        .bind(&collection)
        .execute(&mut *tx)
        .await
        .unwrap();
        let mut plan = writer
            .prepare_in(&mut tx, &f.actor, owner.clone(), AfsAccess::Write)
            .await
            .unwrap();
        plan.apply_in(&mut tx).await.unwrap();
        plan.recheck_in(&mut tx, &f.access).await.unwrap();
        let (sample,experiment):(Option<String>,Option<String>)=sqlx::query_as("SELECT s.perm_id,e.perm_id FROM data_all d LEFT JOIN samples_all s ON s.id=d.samp_id LEFT JOIN experiments_all e ON e.id=d.expe_id WHERE d.code=$1").bind(&id).fetch_one(&mut *tx).await.unwrap();
        assert_eq!(
            sample,
            if kind == RecordClass::Object {
                Some(object.clone())
            } else {
                None
            }
        );
        assert_eq!(experiment, Some(collection.clone()));
        // A later file edit doesn't attach a new dataset and must not apply the
        // collection's dataset-attachment guard a second time.
        sqlx::query("UPDATE experiments_all SET frozen=true,frozen_for_data=true WHERE perm_id=$1")
            .bind(&collection)
            .execute(&mut *tx)
            .await
            .unwrap();
        let mut later = writer
            .prepare_in(&mut tx, &f.actor, owner, AfsAccess::Write)
            .await
            .unwrap();
        assert!(!later.creates_dataset());
        later.apply_in(&mut tx).await.unwrap();
        later.recheck_in(&mut tx, &f.access).await.unwrap();
        tx.rollback().await.unwrap();
    }
    f.close().await;
}
