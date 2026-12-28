use openmis_coordination::{
    control::{ControlStore, DatabaseConfig, initialize},
    operation::{AdmissionEvidence, OperationLimits, OperationRequest, RequestIdentity},
};
use serde_json::json;
use std::{
    collections::BTreeMap,
    time::{SystemTime, UNIX_EPOCH},
};
pub fn configuration(prefix: &str) -> DatabaseConfig {
    let get = |key| {
        std::env::var(format!("OPENMIS_{prefix}_{key}"))
            .expect("Explicit isolated operation fixture required")
    };
    DatabaseConfig::new(get("URL"), get("DATABASE"), get("ROLE"), 4).unwrap()
}
pub async fn setup() -> ControlStore {
    let runtime = configuration("CONTROL_RUNTIME_TEST");
    initialize(
        &configuration("CONTROL_MIGRATION_TEST"),
        runtime.expected_role(),
    )
    .await
    .unwrap();
    let store = ControlStore::connect(runtime).await.unwrap();
    store
        .register_installation(
            "operation-store-fixture",
            json!({"release":"7.0.0","control_only_test":true}),
        )
        .await
        .unwrap();
    let admin = admin().await;
    sqlx::query("UPDATE openmis_control.installation SET active_family='openmis',mode='enabled',epoch=1 WHERE id='operation-store-fixture'").execute(&admin).await.unwrap();
    admin.close().await;
    store
}
pub async fn admin() -> sqlx::PgPool {
    use sqlx::ConnectOptions;
    let options: sqlx::postgres::PgConnectOptions =
        std::env::var("OPENMIS_CONTROL_MIGRATION_TEST_URL")
            .unwrap()
            .parse()
            .unwrap();
    sqlx::postgres::PgPoolOptions::new()
        .max_connections(1)
        .connect_with(options.disable_statement_logging())
        .await
        .unwrap()
}
pub fn request() -> OperationRequest {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    OperationRequest {
        principal: format!("fixture-{unique}"),
        idempotency_key: format!("fixture-key-{unique}"),
        identity: RequestIdentity {
            operation_id: "update_entity".into(),
            target: "entity-1".into(),
            payload: json!({"properties":{"a":{"kind":"text","value":"new"}}}),
            preconditions: BTreeMap::from([("entity-1".into(), "revision-before".into())]),
        },
    }
}
pub fn limits() -> OperationLimits {
    OperationLimits {
        max_pending: 100_000,
        max_request_bytes: 1_048_576,
        max_targets: 128,
    }
}
pub fn evidence() -> AdmissionEvidence {
    AdmissionEvidence {
        participants: vec![],
        allocated_ids: vec!["native-result-allocated-once".into()],
        targets: vec!["entity-1".into()],
    }
}
