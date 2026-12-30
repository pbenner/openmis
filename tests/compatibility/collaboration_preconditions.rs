//! Rollback-only checks in the isolated metadata database, never the Java fixture.
#[path = "../support/native_read_gate.rs"]
mod support;
use openmis_compatibility::openbis_7_0::{
    access::AccessDirectory,
    lifecycle::{LifecycleCommand, LifecycleWriter},
    mutations::{
        Metadata, MutationError, OrganizationCommand, OrganizationWriter, ResearchUpdate,
        ResearchWriter,
    },
    records::{ReadSettings, RecordKind, RecordReader},
    relations::{NativeRelationKey, RelationCommand, RelationReader, RelationWriter},
};
use openmis_domain::{entities::lifecycle::DeletionReason, metadata::definitions::EntityKind};
use serde_json::Value;
use sqlx::{
    ConnectOptions, PgPool,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::{collections::BTreeMap, fs, path::PathBuf, sync::Arc, time::Duration};
use support::{Barrier, Gate};

async fn fixture() -> (PgPool, AccessDirectory, String) {
    let path = PathBuf::from(
        std::env::var_os("OPENMIS_MODEL_WRITE_FIXTURE")
            .expect("Explicit isolated fixture manifest required"),
    );
    assert!(path.is_absolute());
    let manifest: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    assert_eq!(manifest["state"], "ready");
    assert_eq!(manifest["fixture_only"], true);
    assert_eq!(manifest["native_database"], "openmis_model_native");
    assert_eq!(manifest["reference_before"], manifest["reference_after"]);
    let options = fs::read_to_string(manifest["native_url_file"].as_str().unwrap())
        .unwrap()
        .trim()
        .parse::<PgConnectOptions>()
        .unwrap()
        .disable_statement_logging();
    let pool = PgPoolOptions::new()
        .max_connections(3)
        .connect_with(options)
        .await
        .unwrap();
    let identity: (String, String) = sqlx::query_as("SELECT current_database(),current_user::text")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(
        identity,
        ("openmis_model_native".into(), "model_writer".into())
    );
    let access = AccessDirectory::new(pool.clone(), true);
    let actor = access
        .by_name("fixture_admin")
        .await
        .unwrap()
        .unwrap()
        .identity
        .id;
    (pool, access, actor)
}
fn reader(pool: &PgPool) -> RecordReader<Barrier> {
    RecordReader::new(
        pool.clone(),
        AccessDirectory::new(pool.clone(), true),
        Barrier(Arc::new(Gate::default())),
        settings(),
    )
    .unwrap()
}
fn settings() -> ReadSettings {
    ReadSettings {
        max_page_size: 256,
        max_scan: 4096,
        max_native_bytes: 8_388_608,
        deadline: Duration::from_secs(5),
    }
}
fn edit(id: &str, revision: &str) -> ResearchUpdate {
    ResearchUpdate {
        kind: EntityKind::Object,
        id: id.into(),
        expected_revision: revision.into(),
        properties: BTreeMap::new(),
        metadata: Some(Metadata::from([(
            "collaboration".into(),
            "must not overwrite".into(),
        )])),
        movement: None,
    }
}

#[tokio::test]
async fn locked_research_precondition_reads_the_retained_transaction() {
    let (pool, access, actor) = fixture().await;
    let id: String = sqlx::query_scalar("SELECT perm_id FROM samples_all WHERE code='OM1'")
        .fetch_one(&pool)
        .await
        .unwrap();
    let before = reader(&pool)
        .detail(&actor, 0, RecordKind::Objects, &id)
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("UPDATE samples_all SET meta_data=jsonb_build_object('collaboration','newer native value') WHERE perm_id=$1").bind(&id).execute(&mut *tx).await.unwrap();
    let changed = reader(&pool)
        .transaction_record(&mut tx, &actor, RecordKind::Objects, &id)
        .await
        .unwrap();
    assert_ne!(before.revision(), changed.revision());
    let result = ResearchWriter::new(access, reader(&pool))
        .update_in(&mut tx, &actor, edit(&id, before.revision()))
        .await;
    assert_eq!(result.err(), Some(MutationError::Precondition));
    let after = reader(&pool)
        .transaction_record(&mut tx, &actor, RecordKind::Objects, &id)
        .await
        .unwrap();
    assert_eq!(
        after, changed,
        "Rejected validation cannot mutate native state"
    );
    tx.rollback().await.unwrap();
    assert_eq!(
        reader(&pool)
            .detail(&actor, 0, RecordKind::Objects, &id)
            .await
            .unwrap(),
        before
    );
    pool.close().await;
}

#[tokio::test]
async fn stale_revision_precedes_current_lifecycle_conflicts_but_current_revision_still_protects() {
    let (pool, access, actor) = fixture().await;
    let id: String = sqlx::query_scalar("SELECT perm_id FROM samples_all WHERE code='OM1'")
        .fetch_one(&pool)
        .await
        .unwrap();
    let before = reader(&pool)
        .detail(&actor, 0, RecordKind::Objects, &id)
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("UPDATE samples_all SET frozen=true WHERE perm_id=$1")
        .bind(&id)
        .execute(&mut *tx)
        .await
        .unwrap();
    let current = reader(&pool)
        .transaction_record(&mut tx, &actor, RecordKind::Objects, &id)
        .await
        .unwrap();
    let writer = ResearchWriter::new(access.clone(), reader(&pool));
    assert_eq!(
        writer
            .update_in(&mut tx, &actor, edit(&id, before.revision()))
            .await
            .err(),
        Some(MutationError::Precondition)
    );
    assert_eq!(
        writer
            .update_in(&mut tx, &actor, edit(&id, current.revision()))
            .await
            .err(),
        Some(MutationError::Protected)
    );
    // The seeded container exercises lifecycle guards without OM1's cascade.
    let dataset: String = sqlx::query_scalar("SELECT d.code FROM data_all d JOIN data_set_types t ON t.id=d.dsty_id WHERE d.data_set_kind='CONTAINER' AND d.del_id IS NULL AND NOT t.is_managed_internally ORDER BY d.id LIMIT 1").fetch_one(&mut *tx).await.unwrap();
    let before = reader(&pool)
        .transaction_record(&mut tx, &actor, RecordKind::Datasets, &dataset)
        .await
        .unwrap();
    sqlx::query("UPDATE data_all SET frozen=true WHERE code=$1")
        .bind(&dataset)
        .execute(&mut *tx)
        .await
        .unwrap();
    let current = reader(&pool)
        .transaction_record(&mut tx, &actor, RecordKind::Datasets, &dataset)
        .await
        .unwrap();
    let lifecycle = LifecycleWriter::new(access, reader(&pool));
    for (revision, expected) in [
        (before.revision(), MutationError::Precondition),
        (current.revision(), MutationError::Protected),
    ] {
        let command = LifecycleCommand::Delete {
            kind: RecordKind::Datasets,
            id: dataset.clone(),
            expected_revision: revision.into(),
            reason: DeletionReason::parse(Some(String::new())).unwrap(),
        };
        assert_eq!(
            lifecycle.validate_in(&mut tx, &actor, command).await.err(),
            Some(expected)
        );
    }
    tx.rollback().await.unwrap();
    pool.close().await;
}

#[tokio::test]
async fn organization_revisions_are_validated_in_the_locked_transaction() {
    let (pool, access, actor) = fixture().await;
    let id = "OM_FIXTURE";
    let before = reader(&pool)
        .detail(&actor, 0, RecordKind::Spaces, id)
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    sqlx::query(
        "UPDATE spaces SET description='Changed inside the retained transaction' WHERE code=$1",
    )
    .bind(id)
    .execute(&mut *tx)
    .await
    .unwrap();
    let command = OrganizationCommand::UpdateSpace {
        id: id.into(),
        description: Some("must not overwrite".into()),
        expected_revision: before.revision().into(),
    };
    assert_eq!(
        OrganizationWriter::new(access, reader(&pool))
            .validate_in(&mut tx, &actor, command)
            .await
            .err(),
        Some(MutationError::Precondition)
    );
    tx.rollback().await.unwrap();
    pool.close().await;
}

#[tokio::test]
async fn relationship_annotations_change_canonical_revision_without_touching_the_record_stamp() {
    let (pool, access, actor) = fixture().await;
    let (key, id): (i64, String) = sqlx::query_as("SELECT r.id,s.perm_id FROM sample_relationships_all r JOIN samples_all s ON s.id=r.sample_id_parent WHERE r.del_id IS NULL AND s.del_id IS NULL ORDER BY r.id LIMIT 1").fetch_one(&pool).await.unwrap();
    let before = reader(&pool)
        .detail(&actor, 0, RecordKind::Objects, &id)
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    let stamp: Value = sqlx::query_scalar("SELECT to_jsonb(s) FROM samples_all s WHERE perm_id=$1")
        .bind(&id)
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    sqlx::query("UPDATE sample_relationships_all SET parent_annotations=jsonb_build_object('collaboration','native annotation changed') WHERE id=$1").bind(key).execute(&mut *tx).await.unwrap();
    assert_eq!(
        sqlx::query_scalar::<_, Value>("SELECT to_jsonb(s) FROM samples_all s WHERE perm_id=$1")
            .bind(&id)
            .fetch_one(&mut *tx)
            .await
            .unwrap(),
        stamp
    );
    let changed = reader(&pool)
        .transaction_record(&mut tx, &actor, RecordKind::Objects, &id)
        .await
        .unwrap();
    assert_ne!(
        before.revision(),
        changed.revision(),
        "Related native state is part of the full canonical revision"
    );
    assert_eq!(
        ResearchWriter::new(access, reader(&pool))
            .update_in(&mut tx, &actor, edit(&id, before.revision()))
            .await
            .err(),
        Some(MutationError::Precondition)
    );
    tx.rollback().await.unwrap();
    pool.close().await;
}

#[tokio::test]
async fn relation_removal_checks_the_locked_revision_before_freeze_guards() {
    let (pool, access, actor) = fixture().await;
    let (key, parent): (i64, i64) = sqlx::query_as("SELECT r.id,r.sample_id_parent FROM sample_relationships_all r JOIN relationship_types t ON t.id=r.relationship_id JOIN samples_all s ON s.id=r.sample_id_parent JOIN samples_all c ON c.id=r.sample_id_child WHERE r.del_id IS NULL AND s.del_id IS NULL AND c.del_id IS NULL AND t.code='PARENT_CHILD' ORDER BY r.id LIMIT 1").fetch_one(&pool).await.unwrap();
    let id = NativeRelationKey::ObjectProvenance(key).encode().unwrap();
    let barrier = Barrier(Arc::new(Gate::default()));
    let read =
        RelationReader::new(pool.clone(), access.clone(), barrier.clone(), settings()).unwrap();
    let writer = RelationWriter::new(pool.clone(), access, barrier, settings()).unwrap();
    let before = read.detail(&actor, 0, &id).await.unwrap();
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("UPDATE samples_all SET frozen=true,frozen_for_children=true WHERE id=$1")
        .bind(parent)
        .execute(&mut *tx)
        .await
        .unwrap();
    let current = read
        .transaction_relation(&mut tx, &actor, &id)
        .await
        .unwrap();
    assert_ne!(before.revision, current.revision);
    for (revision, expected) in [
        (before.revision, MutationError::Precondition),
        (current.revision, MutationError::Protected),
    ] {
        assert_eq!(
            writer
                .validate_in(
                    &mut tx,
                    &actor,
                    RelationCommand::Remove {
                        id: id.clone(),
                        expected_revision: revision
                    }
                )
                .await
                .err(),
            Some(expected)
        );
    }
    tx.rollback().await.unwrap();
    pool.close().await;
}
