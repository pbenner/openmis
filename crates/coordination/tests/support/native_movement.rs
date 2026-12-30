//! Coordinated placement changes against copied native databases.
use super::{creation_support::stamp, research_support::UpdateHarness, support::reader};
use openmis_compatibility::openbis_7_0::{
    access::AccessDirectory,
    mutations::{
        CreatePlacement, DatasetOwner, Metadata, Movement, MutationError, NativeMutationRules,
        ResearchUpdate, ResearchWriter,
    },
    records::{CanonicalRecord, RecordKind},
};
use openmis_coordination::{coordinator::Coordinator, publication::Publication};
use openmis_domain::metadata::definitions::EntityKind;
use sqlx::PgPool;
use std::collections::BTreeMap;

pub struct Fixture<'a> {
    pub coordinator: &'a Coordinator,
    pub publication: &'a Publication,
    pub pool: &'a PgPool,
    pub actor: &'a str,
    pub unique: u128,
    pub project: &'a str,
    pub collection: &'a str,
    pub object: &'a str,
    pub dataset: &'a str,
    pub destination_space: &'a str,
    pub destination_project: &'a str,
    pub destination_collection: &'a str,
}
async fn component_rows(pool: &PgPool, components: &[String]) -> Vec<serde_json::Value> {
    sqlx::query_scalar("SELECT to_jsonb(s) FROM samples_all s WHERE perm_id=ANY($1) ORDER BY id")
        .bind(components)
        .fetch_all(pool)
        .await
        .unwrap()
}
pub async fn containment(f: Fixture<'_>, components: &[String]) {
    let moves = UpdateHarness {
        coordinator: f.coordinator,
        publication: f.publication,
        pool: f.pool,
        actor: f.actor,
        unique: f.unique,
    };
    let before = component_rows(f.pool, components).await;
    assert_eq!(before.len(), 3);
    assert!(before.iter().all(|r| r["version"] == 1));
    for (label, destination) in [
        ("container_with_components", f.destination_collection),
        ("container_restored", f.collection),
    ] {
        moves
            .move_record(
                label,
                RecordKind::Objects,
                f.object,
                Movement::Object {
                    placement: CreatePlacement::Collection(destination.into()),
                },
                None,
            )
            .await;
        assert_eq!(
            component_rows(f.pool, components).await,
            before,
            "Moving a container does not move or touch its components"
        );
    }
    for (step, (label, destination)) in [
        ("component_collection_destination", f.destination_project),
        ("component_collection_restored", f.project),
    ]
    .into_iter()
    .enumerate()
    {
        moves
            .move_record(
                label,
                RecordKind::Collections,
                f.collection,
                Movement::Collection {
                    project: destination.into(),
                },
                None,
            )
            .await;
        let rows = component_rows(f.pool, components).await;
        for row in &rows[..2] {
            assert_eq!(row["version"], (step + 2) as i32);
            let actual: String = sqlx::query_scalar("SELECT p.perm_id FROM samples_all s JOIN projects p ON p.id=s.proj_id WHERE s.perm_id=$1").bind(row["perm_id"].as_str().unwrap()).fetch_one(f.pool).await.unwrap();
            assert_eq!(actual, destination);
        }
        assert_eq!(
            rows[2], before[2],
            "A component in another collection stays there when its container's collection moves"
        );
    }
}
pub async fn run(fixture: Fixture<'_>) {
    let Fixture {
        coordinator,
        publication,
        pool,
        actor,
        unique,
        project,
        collection,
        object,
        dataset,
        destination_space,
        destination_project,
        destination_collection,
    } = fixture;
    let project = project.to_owned();
    let collection = collection.to_owned();
    let object = object.to_owned();
    let dataset = dataset.to_owned();
    let destination_space = destination_space.to_owned();
    let destination_project = destination_project.to_owned();
    let destination_collection = destination_collection.to_owned();
    let moves = UpdateHarness {
        coordinator,
        publication,
        pool,
        actor,
        unique,
    };
    let mut object_version = 0;
    let mut dataset_version = 0;
    for (label, placement, expected_collection, expected_project, dataset_changed) in [
        (
            "object_destination",
            CreatePlacement::Collection(destination_collection.clone()),
            Some(destination_collection.clone()),
            Some(destination_project.clone()),
            true,
        ),
        (
            "object_space",
            CreatePlacement::Space(destination_space.clone()),
            None,
            None,
            true,
        ),
        (
            "object_project",
            CreatePlacement::Project(project.clone()),
            None,
            Some(project.clone()),
            false,
        ),
        (
            "object_collection",
            CreatePlacement::Collection(collection.clone()),
            Some(collection.clone()),
            Some(project.clone()),
            true,
        ),
        (
            "object_same",
            CreatePlacement::Collection(collection.clone()),
            Some(collection.clone()),
            Some(project.clone()),
            false,
        ),
    ] {
        let metadata = (label == "object_destination")
            .then(|| Metadata::from([("movement".into(), "same transaction".into())]));
        let CanonicalRecord::Object(moved) = moves
            .move_record(
                label,
                RecordKind::Objects,
                &object,
                Movement::Object { placement },
                metadata,
            )
            .await
        else {
            unreachable!()
        };
        if label != "object_same" {
            object_version += 1;
        }
        assert_eq!(
            moved.entity.version,
            Some(object_version),
            "Placement plus metadata increments the native version once"
        );
        let (actual_collection, actual_project, identifier): (Option<String>, Option<String>, String) = sqlx::query_as("SELECT e.perm_id,p.perm_id,s.sample_identifier FROM samples_all s LEFT JOIN experiments_all e ON e.id=s.expe_id LEFT JOIN projects p ON p.id=s.proj_id WHERE s.perm_id=$1")
            .bind(&object).fetch_one(pool).await.unwrap();
        assert_eq!(actual_collection, expected_collection);
        assert_eq!(actual_project, expected_project);
        let expected_identifier: String = sqlx::query_scalar("SELECT '/' || coalesce(sp.code || '/', '') || coalesce(p.code || '/', '') || s.code FROM samples_all s LEFT JOIN spaces sp ON sp.id=s.space_id LEFT JOIN projects p ON p.id=s.proj_id WHERE s.perm_id=$1")
            .bind(&object).fetch_one(pool).await.unwrap();
        assert_eq!(identifier, expected_identifier);
        let (actual_owner, version): (Option<String>, Option<i32>) = sqlx::query_as("SELECT e.perm_id,d.version FROM data_all d LEFT JOIN experiments_all e ON e.id=d.expe_id WHERE d.code=$1").bind(&dataset).fetch_one(pool).await.unwrap();
        if dataset_changed {
            dataset_version += 1;
        }
        assert_eq!(actual_owner, expected_collection);
        assert_eq!(version, Some(dataset_version));
    }
    for (label, owner, expected_object, expected_collection) in [
        (
            "dataset_collection",
            DatasetOwner::Collection(destination_collection.clone()),
            None,
            destination_collection.clone(),
        ),
        (
            "dataset_object",
            DatasetOwner::Object(object.clone()),
            Some(object.clone()),
            collection.clone(),
        ),
    ] {
        let project_before = stamp(pool, RecordKind::Projects, &project).await;
        let CanonicalRecord::Dataset(moved) = moves
            .move_record(
                label,
                RecordKind::Datasets,
                &dataset,
                Movement::Dataset { owner },
                None,
            )
            .await
        else {
            unreachable!()
        };
        dataset_version += 1;
        assert_eq!(moved.entity.version, Some(dataset_version));
        assert_eq!(moved.entity.owner.object, expected_object);
        assert_eq!(moved.entity.owner.collection, Some(expected_collection));
        assert_eq!(
            stamp(pool, RecordKind::Projects, &project).await,
            project_before
        );
    }
    let mut collection_version = 0;
    for (label, destination) in [
        ("collection_destination", &destination_project),
        ("collection_original", &project),
        ("collection_same", &project),
    ] {
        let CanonicalRecord::Collection(moved) = moves
            .move_record(
                label,
                RecordKind::Collections,
                &collection,
                Movement::Collection {
                    project: destination.clone(),
                },
                None,
            )
            .await
        else {
            unreachable!()
        };
        if label != "collection_same" {
            collection_version += 1;
            object_version += 1;
        }
        assert_eq!(moved.entity.version, Some(collection_version));
        assert_eq!(&moved.entity.project, destination);
        assert_eq!(
            stamp(pool, RecordKind::Objects, &object).await.0,
            Some(object_version)
        );
        let actual: Option<i32> = sqlx::query_scalar("SELECT version FROM data_all WHERE code=$1")
            .bind(&dataset)
            .fetch_one(pool)
            .await
            .unwrap();
        assert_eq!(
            actual,
            Some(dataset_version),
            "Moving a collection keeps its dataset collection identity unchanged"
        );
    }
    let before = reader(pool, publication)
        .detail(actor, 0, RecordKind::Objects, &object)
        .await
        .unwrap();
    let command = |placement| ResearchUpdate {
        kind: EntityKind::Object,
        id: object.clone(),
        expected_revision: before.revision().into(),
        properties: BTreeMap::new(),
        metadata: None,
        movement: Some(Movement::Object { placement }),
    };
    for (label, placement, rules, expected) in [
        (
            "shared_with_dataset",
            CreatePlacement::Shared,
            NativeMutationRules::from_native_settings(Some(true), Some(".*")),
            MutationError::Invalid,
        ),
        (
            "collection_required",
            CreatePlacement::Space(destination_space.clone()),
            NativeMutationRules::from_native_settings(Some(true), None),
            MutationError::Invalid,
        ),
        (
            "unknown_rules",
            CreatePlacement::Space(destination_space.clone()),
            NativeMutationRules::default(),
            MutationError::Unsupported,
        ),
    ] {
        let writer = ResearchWriter::new(
            AccessDirectory::new(pool.clone(), true),
            reader(pool, publication),
        )
        .with_native_rules(rules);
        let mut tx = pool.begin().await.unwrap();
        let result = writer
            .update_in(&mut tx, actor, command(placement))
            .await
            .err();
        assert_eq!(result, Some(expected), "{label}");
        tx.rollback().await.unwrap();
    }
    let writer = ResearchWriter::new(
        AccessDirectory::new(pool.clone(), true),
        reader(pool, publication),
    )
    .with_native_rules(NativeMutationRules::from_native_settings(
        Some(true),
        Some(".*"),
    ));
    for frozen in [&collection, &destination_collection] {
        let mut tx = pool.begin().await.unwrap();
        sqlx::query("UPDATE experiments_all SET frozen=true,frozen_for_samp=true WHERE perm_id=$1")
            .bind(frozen)
            .execute(&mut *tx)
            .await
            .unwrap();
        // The native guard change can also change the full record revision.
        // Observe it in this transaction so this case tests the parent guard;
        // stale revisions are rejected separately before business validation.
        let current = reader(pool, publication)
            .transaction_record(&mut tx, actor, RecordKind::Objects, &object)
            .await
            .unwrap();
        let mut guarded = command(CreatePlacement::Collection(destination_collection.clone()));
        guarded.expected_revision = current.revision().into();
        let result = writer.update_in(&mut tx, actor, guarded).await.err();
        assert_eq!(
            result,
            Some(MutationError::Protected),
            "Both old and new parent guards apply"
        );
        tx.rollback().await.unwrap();
    }
    let mut held = pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM data_all WHERE code=$1 FOR UPDATE")
        .bind(&dataset)
        .execute(&mut *held)
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    let result = writer
        .update_in(
            &mut tx,
            actor,
            command(CreatePlacement::Collection(destination_collection.clone())),
        )
        .await
        .err();
    assert_eq!(
        result,
        Some(MutationError::Busy),
        "Implicitly moved datasets must be locked"
    );
    tx.rollback().await.unwrap();
    held.rollback().await.unwrap();
    let mut tx = pool.begin().await.unwrap();
    let mut plan = writer
        .update_in(
            &mut tx,
            actor,
            command(CreatePlacement::Collection(destination_collection.clone())),
        )
        .await
        .unwrap();
    plan.apply_in(&mut tx).await.unwrap();
    sqlx::query("UPDATE data_all SET expe_id=(SELECT id FROM experiments_all WHERE perm_id=$2) WHERE code=$1").bind(&dataset).bind(&collection).execute(&mut *tx).await.unwrap();
    assert_eq!(
        plan.recheck_in(&mut tx, &AccessDirectory::new(pool.clone(), true))
            .await,
        Err(MutationError::Changed),
        "A late implicit-owner change invalidates the plan"
    );
    tx.rollback().await.unwrap();
    let after = reader(pool, publication)
        .detail(actor, 0, RecordKind::Objects, &object)
        .await
        .unwrap();
    assert_eq!(
        after.revision(),
        before.revision(),
        "Rejected and rolled-back movements leave the public record unchanged"
    );
}
