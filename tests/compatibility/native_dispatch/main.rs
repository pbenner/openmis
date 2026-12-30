//! Public command decoding, durable dispatch and typed results on native copies.
mod access;
mod access_http;
#[path = "../../../crates/coordination/tests/support/isolated.rs"]
mod isolated;
mod research;
mod support;
use openmis_compatibility::openbis_7_0::{
    access::AccessDirectory,
    mutations::NativeMutationRules,
    records::{ReadSettings, RecordKind, RecordReader},
    storage::{AuxiliaryIdentity, AuxiliaryKind},
};
use openmis_contracts::{Wire, dto};
use openmis_coordination::{
    coordinator::{Coordinator, CoordinatorLimits},
    inspection::OperationScope,
    jobs::{JobLimits, JobQueue, Submission},
    operation::{OperationLimits, OperationRequest, OperationState, RequestIdentity},
    participant::{PgInventory, PgParticipantSettings},
    publication::{Publication, ReadLimits},
    storage_participant::StorageInventory,
};
use openmis_server::{
    services::native::{MessagesSettings, NativeDispatcher, NativeServices, NativeSettings},
    worker::{DispatchOutcome, JobDispatcher},
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn native_dispatch_returns_typed_published_results_and_rejects_stale_requests() {
    let db = isolated::create().await;
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let code = format!("OM_RUST_{}", db.installation.replace('-', "_")).to_ascii_uppercase();
    let settings: Vec<_> = ["MAIN", "MESSAGES", "PATHINFO"]
        .into_iter()
        .map(|suffix| {
            let get = |key| {
                std::env::var(format!("OPENMIS_NATIVE_{suffix}_{key}"))
                    .expect("Explicit isolated native copy required")
            };
            PgParticipantSettings {
                resource: format!("native-{}", suffix.to_lowercase()),
                database_url: get("URL"),
                database: get("DATABASE"),
                role: get("ROLE"),
                system_identifier: get("SYSTEM_IDENTIFIER"),
                prepare_budget: 56,
                max_connections: 4,
                statement_timeout_seconds: 5,
            }
        })
        .collect();
    let native = support::pool(&settings[0].database_url).await;
    let versions: std::collections::BTreeMap<_, _> = settings
        .iter()
        .zip(["213", "001", "010"])
        .map(|(setting, version)| (setting.database.clone(), version))
        .collect();
    let manifest = json!({"release":"7.0.0","native_copy_test":true,"database_versions":versions});
    sqlx::query("UPDATE openmis_control.installation SET release_manifest=$1 WHERE singleton")
        .bind(manifest)
        .execute(&db.admin)
        .await
        .unwrap();
    let pause = Arc::new(support::Pause::default());
    let coordinator = Coordinator::open(
        db.store.clone(),
        1,
        PgInventory::connect(settings).await.unwrap(),
        StorageInventory::open(db.store.clone(), vec![], None)
            .await
            .unwrap(),
        CoordinatorLimits {
            operations: OperationLimits {
                max_pending: 64,
                max_request_bytes: 8192,
                max_targets: 64,
            },
            max_active: 4,
            max_result_bytes: 1_048_576,
        },
        Some(pause.clone()),
    )
    .await
    .unwrap();
    let publication = Publication::new(
        db.store.clone(),
        ReadLimits {
            max_resources: 1024,
            max_response_bytes: 8_388_608,
            max_active_reads: 8,
            max_wait: Duration::ZERO,
            poll_interval: Duration::from_millis(10),
            deadline: Duration::from_secs(3),
        },
    )
    .unwrap();
    let directory = AccessDirectory::new(native.clone(), true);
    let actor = directory
        .by_name("fixture_admin")
        .await
        .unwrap()
        .unwrap()
        .identity
        .id;
    let messages = support::pool(&std::env::var("OPENMIS_NATIVE_MESSAGES_URL").unwrap()).await;
    let read_settings = ReadSettings {
        max_page_size: 200,
        max_scan: 8192,
        max_native_bytes: 8_388_608,
        deadline: Duration::from_secs(5),
    };
    let services = NativeServices::new(
        native.clone(),
        directory,
        publication.clone(),
        NativeSettings {
            main_resource: "native-main".into(),
            messages: Some(MessagesSettings {
                resource: "native-messages".into(),
                identity: AuxiliaryIdentity {
                    kind: AuxiliaryKind::Messages,
                    database: std::env::var("OPENMIS_NATIVE_MESSAGES_DATABASE").unwrap(),
                    system_identifier: std::env::var("OPENMIS_NATIVE_MESSAGES_SYSTEM_IDENTIFIER")
                        .unwrap(),
                },
                pool: messages.clone(),
            }),
            default_datastore: Some("DSS1".into()),
            rules: NativeMutationRules::from_native_settings(Some(true), Some(".*")),
            reads: read_settings,
        },
    )
    .unwrap();
    let coordinator = Arc::new(coordinator);
    let dispatcher = NativeDispatcher::new(coordinator.clone(), services.clone());
    let queue = JobQueue::new(
        db.store.clone(),
        JobLimits {
            max_pending: 64,
            max_running: 4,
            max_request_bytes: 1_048_576,
            lease_seconds: 120,
        },
    )
    .unwrap();
    let records = Arc::new(
        openmis_server::services::records::RecordServices::new(
            native.clone(),
            AccessDirectory::new(native.clone(), true),
            publication.clone(),
            db.store.clone(),
            read_settings,
        )
        .unwrap(),
    );
    let harness = support::Harness {
        records,
        access: AccessDirectory::new(native.clone(), true),
        pause,
        store: db.store.clone(),
        queue,
        dispatcher,
        actor: actor.clone(),
        key: unique.to_string(),
    };
    let reader = RecordReader::new(
        native.clone(),
        AccessDirectory::new(native.clone(), true),
        publication.clone(),
        read_settings,
    )
    .unwrap();
    let create = harness.request(
        "space",
        "create_entity",
        "records:spaces",
        json!({"code":code.to_lowercase(),"description":"worker receipt"}),
        None,
    );
    let created = harness.success(create.clone()).await;
    assert_eq!(created["kind"], "entity");
    assert_eq!(created["value"]["code"], code);
    let record = reader
        .detail(&actor, 0, RecordKind::Spaces, &code)
        .await
        .unwrap();
    assert_eq!(created["value"]["revision"], record.revision());
    let Submission::ExistingOperation(replayed) = harness.queue.submit(create).await.unwrap()
    else {
        panic!("Stable native receipt required")
    };
    assert_eq!(
        replayed
            .result_body
            .as_deref()
            .map(|s| serde_json::from_str::<Value>(s).unwrap()),
        Some(created)
    );
    let immutable = sqlx::query(
        "UPDATE openmis_control.operation SET receipt_authorization='{}'::jsonb WHERE id=$1",
    )
    .bind(&replayed.id)
    .execute(&db.admin)
    .await
    .expect_err("Retained authorization evidence must be immutable");
    assert_eq!(
        immutable
            .as_database_error()
            .and_then(|e| e.code())
            .as_deref(),
        Some("P0001")
    );
    let target =
        openmis_compatibility::openbis_7_0::records::record_resource(RecordKind::Spaces, &code);
    let update = harness.request(
        "update",
        "update_entity",
        &target,
        json!({"description":"changed by worker"}),
        Some(record.revision()),
    );
    let updated = harness.success(update).await;
    let changed = reader
        .detail(&actor, 0, RecordKind::Spaces, &code)
        .await
        .unwrap();
    assert_eq!(updated["value"]["revision"], changed.revision());
    assert_ne!(record.revision(), changed.revision());
    harness
        .reject(
            harness.request(
                "stale",
                "update_entity",
                &target,
                json!({"description":"must reject"}),
                Some(record.revision()),
            ),
            "precondition_failed",
        )
        .await;
    harness
        .reject(
            harness.request(
                "rename",
                "update_entity",
                &target,
                json!({"code":"UNSUPPORTED_RENAME"}),
                Some(changed.revision()),
            ),
            "protected",
        )
        .await;
    let deleted = harness
        .success(harness.request(
            "delete",
            "delete_entity",
            &target,
            json!({}),
            Some(changed.revision()),
        ))
        .await;
    assert_eq!(
        deleted,
        json!({"kind":"deletion","value":{"target_type":"spaces","target_id":code,"purged":true}})
    );
    research::run(&harness, &native, &publication, read_settings, &code).await;
    access::run(&harness, coordinator, services, &native, &publication).await;
    let pending: i64 =
        sqlx::query_scalar("SELECT count(*) FROM openmis_control.publication_barrier")
            .fetch_one(&db.admin)
            .await
            .unwrap();
    assert_eq!(pending, 0);
    native.close().await;
    messages.close().await;
    db.admin.close().await;
}
