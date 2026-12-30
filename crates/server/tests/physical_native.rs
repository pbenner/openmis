//! Catalog adapter checks in fresh restored native copies. Joint native/storage
//! publication requires separate coordinator integration coverage.
#[path = "model_activation/fixture.rs"]
#[allow(dead_code, reason = "Shared isolated fixture includes model helpers.")]
mod fixture;
use fixture as model_fixture;
#[path = "afs_publication/fixture.rs"]
#[allow(
    dead_code,
    reason = "Shared isolated auxiliary fixture also has storage helpers."
)]
mod auxiliary_fixture;
#[path = "physical_native/guidance.rs"]
mod guidance;
#[path = "physical_native/pathinfo.rs"]
mod pathinfo;
#[path = "physical_native/publication.rs"]
mod publication;
#[path = "physical_native/verification.rs"]
mod verification;
use openmis_compatibility::openbis_7_0::{
    mutations::{
        CreationKind, DatasetOwner, Metadata, MutationError, NativeMutationRules,
        PhysicalRegistration, ResearchCreation, ResearchWriter,
    },
    records::{ReadSettings, RecordReader},
};
use openmis_domain::entities::values::Properties;
use serde_json::Value;
use std::time::Duration;

fn writer(f: &fixture::Fixture) -> ResearchWriter<openmis_coordination::publication::Publication> {
    ResearchWriter::new(
        f.access.clone(),
        RecordReader::new(
            f.native.clone(),
            f.access.clone(),
            f.publication.clone(),
            ReadSettings {
                max_page_size: 100,
                max_scan: 4096,
                max_native_bytes: 8_388_608,
                deadline: Duration::from_secs(10),
            },
        )
        .unwrap(),
    )
    .with_native_rules(NativeMutationRules::from_native_settings(
        Some(true),
        Some(".*"),
    ))
}
async fn command(f: &fixture::Fixture, bound: bool) -> ResearchCreation {
    let type_code: String = sqlx::query_scalar("SELECT code FROM data_set_types t WHERE NOT t.is_managed_internally AND NOT EXISTS(SELECT 1 FROM data_set_type_property_types a WHERE a.dsty_id=t.id) ORDER BY t.id LIMIT 1").fetch_one(&f.native).await.unwrap();
    let (datastore, store_uuid): (String, String) =
        sqlx::query_as("SELECT code,uuid FROM data_stores ORDER BY id LIMIT 1")
            .fetch_one(&f.native)
            .await
            .unwrap();
    let owner = if bound {
        DatasetOwner::Object(sqlx::query_scalar("SELECT s.perm_id FROM samples_all s JOIN experiments_all e ON e.id=s.expe_id JOIN sample_types t ON t.id=s.saty_id WHERE s.del_id IS NULL AND e.del_id IS NULL AND NOT s.frozen_for_data AND NOT e.frozen_for_data AND NOT t.is_managed_internally ORDER BY s.id LIMIT 1").fetch_one(&f.native).await.unwrap())
    } else {
        DatasetOwner::Collection(sqlx::query_scalar("SELECT e.perm_id FROM experiments_all e JOIN experiment_types t ON t.id=e.exty_id WHERE e.del_id IS NULL AND NOT e.frozen_for_data AND NOT t.is_managed_internally ORDER BY e.id LIMIT 1").fetch_one(&f.native).await.unwrap())
    };
    ResearchCreation {
        kind: CreationKind::PhysicalDataset {
            owner,
            datastore,
            storage: PhysicalRegistration {
                store_uuid,
                share: "1".into(),
                size_bytes: 58,
            },
        },
        code: None,
        type_code,
        properties: Properties::new(),
        metadata: Metadata::new(),
    }
}

#[tokio::test]
async fn physical_creation_matches_native_storage_flags_ownership_and_rolls_back() {
    let f = fixture::fixture().await;
    let writer = writer(&f);
    for bound in [false, true] {
        let command = command(&f, bound).await;
        let mut tx = f.native.begin().await.unwrap();
        let mut plan = writer.create_in(&mut tx, &f.actor, command).await.unwrap();
        let location = plan.physical_location().unwrap().to_owned();
        assert!(location.ends_with(plan.code()));
        assert_eq!(location.split('/').count(), 5);
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM data_all WHERE code=$1")
                .bind(plan.code())
                .fetch_one(&mut *tx)
                .await
                .unwrap(),
            0
        );
        plan.apply_in(&mut tx).await.unwrap();
        plan.recheck_in(&mut tx, &f.access).await.unwrap();
        let row: Value = sqlx::query_scalar("SELECT jsonb_build_object('dataset',to_jsonb(d),'physical',to_jsonb(e)) FROM data_all d JOIN external_data e ON e.id=d.id WHERE d.code=$1").bind(plan.code()).fetch_one(&mut *tx).await.unwrap();
        let observed: Value = serde_json::from_str(include_str!(
            "../../../fixtures/files/openbis-7.0.0-physical-uploads.json"
        ))
        .unwrap();
        let case = &observed["cases"][if bound { "bound_object" } else { "collection" }]["catalog"];
        for field in [
            "data_set_kind",
            "afs_data",
            "is_derived",
            "is_valid",
            "version",
        ] {
            assert_eq!(row["dataset"][field], case["dataset"][0][field], "{field}");
        }
        for field in [
            "size",
            "status",
            "h5_folders",
            "h5ar_folders",
            "speed_hint",
            "is_complete",
            "present_in_archive",
            "archiving_requested",
            "storage_confirmation",
            "unarchiving_requested",
        ] {
            assert_eq!(
                row["physical"][field], case["physical"][0][field],
                "{field}"
            );
        }
        assert_eq!(row["physical"]["location"], location);
        assert_eq!(row["dataset"]["pers_id_registerer"].to_string(), f.actor);
        assert!(!row["dataset"]["expe_id"].is_null());
        assert_eq!(row["dataset"]["samp_id"].is_null(), !bound);
        let history: Vec<Value> = sqlx::query_scalar(
            "SELECT to_jsonb(h) FROM data_set_relationships_history h WHERE main_data_id=$1",
        )
        .bind(row["dataset"]["id"].as_i64().unwrap())
        .fetch_all(&mut *tx)
        .await
        .unwrap();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0]["relation_type"], "OWNED");
        assert_eq!(
            history[0]["entity_kind"],
            if bound { "SAMPLE" } else { "EXPERIMENT" }
        );
        assert_eq!(history[0]["pers_id_author"].to_string(), f.actor);
        let id = plan.id().to_owned();
        tx.rollback().await.unwrap();
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM data_all WHERE code=$1")
                .bind(id)
                .fetch_one(&f.native)
                .await
                .unwrap(),
            0
        );
    }
}

#[tokio::test]
async fn physical_creation_rechecks_store_identity_size_paths_and_authorization() {
    let f = fixture::fixture().await;
    let writer = writer(&f);
    for mode in ["uuid", "share", "size", "permission"] {
        let mut command = command(&f, false).await;
        let CreationKind::PhysicalDataset { storage, .. } = &mut command.kind else {
            panic!("physical")
        };
        match mode {
            "uuid" => storage.store_uuid = "wrong-store".into(),
            "share" => storage.share = "../escape".into(),
            "size" => storage.size_bytes = u64::MAX,
            _ => {}
        }
        let mut tx = f.native.begin().await.unwrap();
        let actor = if mode == "permission" {
            &f.observer
        } else {
            &f.actor
        };
        let result = writer.create_in(&mut tx, actor, command).await;
        assert!(
            matches!(
                result,
                Err(MutationError::Invalid
                    | MutationError::Unsupported
                    | MutationError::Forbidden
                    | MutationError::NotFound)
            ),
            "{mode}"
        );
        tx.rollback().await.unwrap();
    }
}

#[tokio::test]
async fn container_creation_retains_its_existing_flags_and_has_no_physical_row() {
    let f = fixture::fixture().await;
    let writer = writer(&f);
    let mut command = command(&f, false).await;
    let CreationKind::PhysicalDataset {
        owner, datastore, ..
    } = command.kind
    else {
        panic!("expected physical fixture command")
    };
    command.kind = CreationKind::ContainerDataset { owner, datastore };
    let mut tx = f.native.begin().await.unwrap();
    let mut plan = writer.create_in(&mut tx, &f.actor, command).await.unwrap();
    assert!(plan.physical_location().is_none());
    plan.apply_in(&mut tx).await.unwrap();
    plan.recheck_in(&mut tx, &f.access).await.unwrap();
    let actual: (String, bool, bool, bool) = sqlx::query_as("SELECT data_set_kind::text,is_derived,afs_data,EXISTS(SELECT 1 FROM external_data e WHERE e.id=d.id) FROM data_all d WHERE code=$1")
        .bind(plan.code()).fetch_one(&mut *tx).await.unwrap();
    assert_eq!(actual, ("CONTAINER".into(), true, false, false));
    tx.rollback().await.unwrap();
}
