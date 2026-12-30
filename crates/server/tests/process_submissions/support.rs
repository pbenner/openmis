use openmis_coordination::{
    control::{ControlStore, DatabaseConfig, initialize},
    operation::{OperationRequest, RequestIdentity},
};
use openmis_domain::{authorization::Action, process::Workspace};
use openmis_server::services::processes::{Error, ProcessAccess, ProcessServices};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
#[path = "../../../../tests/support/catalog.rs"]
mod catalog;
#[path = "../../../../tests/support/dataset_catalog.rs"]
mod dataset_catalog;
pub fn config(prefix: &str) -> DatabaseConfig {
    let get = |key| {
        std::env::var(format!("OPENMIS_{prefix}_{key}"))
            .expect("A fresh isolated process-submission control fixture is required")
    };
    DatabaseConfig::new(get("URL"), get("DATABASE"), get("ROLE"), 8).unwrap()
}
pub async fn admin() -> sqlx::PgPool {
    use sqlx::ConnectOptions;
    let options: sqlx::postgres::PgConnectOptions =
        std::env::var("OPENMIS_CONTROL_MIGRATION_TEST_URL")
            .unwrap()
            .parse()
            .unwrap();
    sqlx::postgres::PgPoolOptions::new()
        .max_connections(2)
        .connect_with(options.disable_statement_logging())
        .await
        .unwrap()
}
pub fn request(
    operation: &str,
    target: &str,
    payload: Value,
    revision: Option<&str>,
) -> OperationRequest {
    OperationRequest {
        principal: "guidance-fixture-actor".into(),
        idempotency_key: format!(
            "process-submission-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ),
        identity: RequestIdentity {
            operation_id: operation.into(),
            target: target.into(),
            payload,
            preconditions: revision
                .map(|r| BTreeMap::from([(target.into(), r.into())]))
                .unwrap_or_default(),
        },
    }
}
pub struct Access;
impl ProcessAccess for Access {
    async fn authorize(
        &self,
        actor: &str,
        workspace: &Workspace,
        _action: Action,
        _now: i64,
    ) -> Result<(), Error> {
        if actor == "guidance-fixture-actor"
            && workspace.kind == "spaces"
            && workspace.id == "CONTROL_TEST"
        {
            Ok(())
        } else {
            Err(Error::NotFound)
        }
    }
}
fn service(store: ControlStore) -> ProcessServices<Access> {
    ProcessServices::new(store, Access, Duration::from_secs(30), 2).unwrap()
}
pub async fn setup() -> (ControlStore, Value) {
    let runtime = config("CONTROL_RUNTIME_TEST");
    initialize(&config("CONTROL_MIGRATION_TEST"), runtime.expected_role())
        .await
        .unwrap();
    let store = ControlStore::connect(runtime).await.unwrap();
    store
        .register_installation(
            "process-submissions-control-fixture",
            json!({"control_only_test":true}),
        )
        .await
        .unwrap();
    sqlx::query("UPDATE openmis_control.installation SET mode='enabled',active_family='openmis',epoch=1 WHERE singleton").execute(&admin().await).await.unwrap();
    let (manifest, release, document) = catalog::fixture();
    store
        .install_supplied_catalog(&manifest, &[(&release, &document)])
        .await
        .unwrap();
    let draft = json!({"name":"Measurement","purpose":"Control journal test","workspace":{"kind":"spaces","id":"CONTROL_TEST"},"schema_release_ids":[release.id()],"proposal_ids":[],"steps":[{"id":"measure","title":"Measure","instructions":"Record stage","responsible_roles":[],"inputs":[],"outputs":[{"schema_release_id":release.id(),"kind":"objects","type_code":"QUALITY_SPECIMEN"}],"required_properties":[],"depends_on":[]}]});
    let process = publish(&store, draft).await;
    (store, process)
}
pub async fn dataset_process(store: &ControlStore) -> Value {
    let (manifest, release, document) =
        catalog::from_document(dataset_catalog::document(), "catalog-dataset-fixture-1");
    store
        .install_supplied_catalog(&manifest, &[(&release, &document)])
        .await
        .unwrap();
    let draft = json!({"name":"Dataset measurement","purpose":"Control journal test","workspace":{"kind":"spaces","id":"CONTROL_TEST"},"schema_release_ids":[release.id()],"proposal_ids":[],"steps":[{"id":"measure","title":"Measure","instructions":"Upload data","responsible_roles":[],"inputs":[],"outputs":[{"schema_release_id":release.id(),"kind":"datasets","type_code":"QUALITY_SPECIMEN"}],"required_properties":[],"depends_on":[]}]});
    publish(store, draft).await
}
async fn publish(store: &ControlStore, draft: Value) -> Value {
    let services = service(store.clone());
    let created = services
        .submit(request("create_process", "processes", draft, None), 0)
        .await
        .unwrap();
    let created: Value = serde_json::from_str(created.result_body.as_ref().unwrap()).unwrap();
    let p = &created["value"];
    let published = services
        .submit(
            request(
                "publish_process",
                p["id"].as_str().unwrap(),
                json!({"expected_draft_revision":p["revision"]}),
                p["revision"].as_str(),
            ),
            0,
        )
        .await
        .unwrap();
    let published: Value = serde_json::from_str(published.result_body.as_ref().unwrap()).unwrap();
    published["value"].clone()
}
pub async fn change_head(store: &ControlStore, id: &str) {
    let process = store.process_definition(id, None).await.unwrap();
    let mut draft = process.draft;
    draft.name.push_str(" edited");
    service(store.clone())
        .submit(
            request(
                "update_process",
                id,
                serde_json::to_value(draft).unwrap(),
                Some(&process.revision),
            ),
            0,
        )
        .await
        .unwrap();
}

pub fn participant() -> openmis_coordination::participant::PgParticipantSettings {
    let get = |key| {
        std::env::var(format!("OPENMIS_GUIDANCE_PARTICIPANT_{key}"))
            .expect("Explicit controlled participant required")
    };
    openmis_coordination::participant::PgParticipantSettings {
        resource: "fixture".into(),
        database_url: get("URL"),
        database: get("DATABASE"),
        role: get("ROLE"),
        system_identifier: get("SYSTEM_IDENTIFIER"),
        prepare_budget: 16,
        max_connections: 2,
        statement_timeout_seconds: 30,
    }
}
pub async fn participant_pool() -> sqlx::PgPool {
    use sqlx::ConnectOptions;
    let options: sqlx::postgres::PgConnectOptions = participant().database_url.parse().unwrap();
    sqlx::postgres::PgPoolOptions::new()
        .max_connections(2)
        .connect_with(options.disable_statement_logging())
        .await
        .unwrap()
}
