//! Explicit maintenance of a selected, undecided test incident. This is not a
//! production recovery command and is never part of unattended test targets.
use openmis_coordination::{
    control::{ControlStore, DatabaseConfig},
    coordinator::{
        Coordinator, CoordinatorError, CoordinatorLimits, Execution, ResultVerifier, Verification,
    },
    decision::DecisionInput,
    operation::{OperationLimits, OperationState, Outcome},
    participant::{PgInventory, PgParticipantSettings},
    publication::{Publication, ReadLimits},
    storage_participant::StorageInventory,
};
use serde_json::Value;
use sqlx::{
    ConnectOptions, PgPool,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::time::Duration;
struct Absent {
    pool: PgPool,
    id: String,
}
impl ResultVerifier for Absent {
    async fn verify(&self, v: &Verification<'_>) -> Result<(), CoordinatorError> {
        if v.outcome != Outcome::Abort || v.operation.targets != vec![self.id.clone()] {
            return Err(CoordinatorError::Verification);
        }
        let exists: bool =
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM experiments_all WHERE perm_id=$1)")
                .bind(&self.id)
                .fetch_one(&self.pool)
                .await
                .map_err(|_| CoordinatorError::Verification)?;
        if exists {
            Err(CoordinatorError::Verification)
        } else {
            Ok(())
        }
    }
}
#[tokio::test]
async fn abort_explicit_undecided_collection_fixture_incident() {
    let path = std::env::var("OPENMIS_NATIVE_OBSERVATIONS")
        .expect("Explicit fixture incident record required");
    let incident: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    assert_eq!(incident["format"], "openmis.fixture-undecided-collection/1");
    let database = incident["database"].as_str().unwrap();
    assert!(database.starts_with("storage_control_"));
    let operation = incident["operation"].as_str().unwrap();
    let id = incident["native_id"].as_str().unwrap();
    let epoch = incident["epoch"].as_i64().unwrap();
    let mut url =
        url::Url::parse(&std::env::var("OPENMIS_CONTROL_RUNTIME_TEST_URL").unwrap()).unwrap();
    url.set_path(database);
    let store = ControlStore::connect(
        DatabaseConfig::new(
            url.to_string(),
            database.into(),
            std::env::var("OPENMIS_CONTROL_RUNTIME_TEST_ROLE").unwrap(),
            4,
        )
        .unwrap(),
    )
    .await
    .unwrap();
    let control = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(
            url.as_str()
                .parse::<PgConnectOptions>()
                .unwrap()
                .disable_statement_logging(),
        )
        .await
        .unwrap();
    let safe:bool=sqlx::query_scalar("SELECT active_family='openmis' AND mode='enabled' AND epoch=$1 AND release_manifest->'native_copy_test'='true'::jsonb FROM openmis_control.installation WHERE singleton").bind(epoch).fetch_one(&control).await.unwrap();
    assert!(
        safe,
        "Only this active copied-database fixture can be maintained"
    );
    let state:(String,Option<String>,Vec<String>)=sqlx::query_as("SELECT state,decision,ARRAY(SELECT jsonb_array_elements_text(targets)) FROM openmis_control.operation WHERE id=$1 AND owner_epoch=$2").bind(operation).bind(epoch).fetch_one(&control).await.unwrap();
    assert_eq!(state, ("recovering".into(), None, vec![id.into()]));
    let settings: Vec<_> = ["MAIN", "MESSAGES", "PATHINFO"]
        .into_iter()
        .map(|suffix| {
            let get = |key| std::env::var(format!("OPENMIS_NATIVE_{suffix}_{key}")).unwrap();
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
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect_with(
            settings[0]
                .database_url
                .parse::<PgConnectOptions>()
                .unwrap()
                .disable_statement_logging(),
        )
        .await
        .unwrap();
    let coordinator = Coordinator::open(
        store.clone(),
        epoch,
        PgInventory::connect(settings).await.unwrap(),
        StorageInventory::open(store.clone(), vec![], None)
            .await
            .unwrap(),
        CoordinatorLimits {
            operations: OperationLimits {
                max_pending: 64,
                max_request_bytes: 8192,
                max_targets: 64,
            },
            max_active: 4,
            max_result_bytes: 8192,
        },
        None,
    )
    .await
    .unwrap();
    store
        .record_decision(
            operation,
            epoch,
            DecisionInput {
                outcome: Outcome::Abort,
                result_body: None,
                result_identity: None,
                error_code: Some("fixture_invalid_result".into()),
                max_result_bytes: 8192,
            },
        )
        .await
        .unwrap();
    let Execution::Resolved(proof) = coordinator
        .resume_decided(
            operation,
            &Absent {
                pool: pool.clone(),
                id: id.into(),
            },
        )
        .await
        .unwrap()
    else {
        panic!("Durable fixture abort must resolve")
    };
    let publication = Publication::new(
        store.clone(),
        ReadLimits {
            max_resources: 1024,
            max_response_bytes: 8_388_608,
            max_active_reads: 4,
            max_wait: Duration::ZERO,
            poll_interval: Duration::from_millis(10),
            deadline: Duration::from_secs(3),
        },
    )
    .unwrap();
    assert_eq!(
        publication.publish(proof).await.unwrap().state,
        OperationState::Failed
    );
    let pending: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_prepared_xacts WHERE database=current_database()",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(pending, 0);
    pool.close().await;
    control.close().await;
    store.close().await;
}
