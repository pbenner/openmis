//! Durable process service against isolated PostgreSQL, with controlled access.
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

#[path = "../../../tests/support/catalog.rs"]
mod fixture;

struct Access;
impl ProcessAccess for Access {
    async fn authorize(
        &self,
        actor: &str,
        workspace: &Workspace,
        action: Action,
        _now: i64,
    ) -> Result<(), Error> {
        if workspace.id != "project-1" || !matches!(actor, "steward" | "reader") {
            return Err(Error::NotFound);
        }
        if actor == "reader" && action != Action::Read {
            return Err(Error::Forbidden);
        }
        Ok(())
    }
}
struct Preview {
    release_id: String,
    bundle: openmis_domain::metadata::bundle::ModelBundle,
}
impl openmis_server::services::processes::ProposalPreviews for Preview {
    async fn load(
        &self,
        _actor: &str,
        ids: &[String],
    ) -> Result<Vec<openmis_server::services::processes::PendingPreview>, Error> {
        if ids.is_empty() {
            return Ok(vec![]);
        }
        if ids != ["pending-proposal"] {
            return Err(Error::NotFound);
        }
        Ok(vec![openmis_server::services::processes::PendingPreview {
            proposal_id: "pending-proposal".into(),
            base_release_ids: vec![self.release_id.clone()],
            bundle: self.bundle.clone(),
        }])
    }
}
fn pending_bundle(document: &str) -> openmis_domain::metadata::bundle::ModelBundle {
    let mut value: Value = serde_json::from_str(document).unwrap();
    let mut property = value["definitions"]["propertyDefinitions"][0].clone();
    property["ref"]["code"] = json!("QUALITY_NOTE");
    value["definitions"]["propertyDefinitions"]
        .as_array_mut()
        .unwrap()
        .push(property);
    let mut assignment = value["definitions"]["propertyAssignments"][0].clone();
    assignment["id"] = json!("object/QUALITY_SPECIMEN/QUALITY_NOTE");
    assignment["property"]["code"] = json!("QUALITY_NOTE");
    value["definitions"]["propertyAssignments"]
        .as_array_mut()
        .unwrap()
        .push(assignment);
    for key in ["declaredAssignments", "effectiveAssignments"] {
        value["definitions"]["entityTypes"][0]["ancestry"][key]
            .as_array_mut()
            .unwrap()
            .push(json!("object/QUALITY_SPECIMEN/QUALITY_NOTE"));
    }
    // Deliberately pending: no independent source reconciliation or approval is claimed.
    openmis_server::model_bundle::parse(&value.to_string()).unwrap()
}
fn config(prefix: &str) -> DatabaseConfig {
    let get = |key| {
        std::env::var(format!("OPENMIS_{prefix}_{key}"))
            .expect("Isolated governance control fixture required")
    };
    DatabaseConfig::new(get("URL"), get("DATABASE"), get("ROLE"), 4).unwrap()
}
fn request(operation: &str, id: &str, payload: Value, revision: Option<&str>) -> OperationRequest {
    OperationRequest {
        principal: "steward".into(),
        idempotency_key: format!(
            "process-test-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ),
        identity: RequestIdentity {
            operation_id: operation.into(),
            target: id.into(),
            payload,
            preconditions: revision
                .map(|r| BTreeMap::from([(id.into(), r.into())]))
                .unwrap_or_default(),
        },
    }
}
fn body(receipt: &openmis_coordination::operation::OperationRecord) -> Value {
    serde_json::from_str(receipt.result_body.as_ref().unwrap()).unwrap()
}
#[tokio::test]
async fn process_publication_preserves_history_and_retries_and_rejects_stale_or_unreviewed_changes()
{
    let runtime = config("CONTROL_RUNTIME_TEST");
    initialize(&config("CONTROL_MIGRATION_TEST"), runtime.expected_role())
        .await
        .unwrap();
    let store = ControlStore::connect(runtime).await.unwrap();
    store
        .register_installation("catalog-store-fixture", json!({"control_only_test":true}))
        .await
        .unwrap();
    let (manifest, release, document) = fixture::fixture();
    store
        .install_supplied_catalog(&manifest, &[(&release, &document)])
        .await
        .unwrap();
    let before = store.installation().await.unwrap();
    let services = ProcessServices::with_previews(
        store.clone(),
        Access,
        Preview {
            release_id: release.id().into(),
            bundle: pending_bundle(&document),
        },
        Duration::from_secs(30),
        4,
    )
    .unwrap();
    let draft = json!({"name":"Specimen quality","purpose":"Review measured specimens","workspace":{"kind":"projects","id":"project-1"},"schema_release_ids":[release.id()],"proposal_ids":[],"steps":[{"id":"receive","title":"Receive","instructions":"Measure","responsible_roles":["technician"],"inputs":[],"outputs":[{"schema_release_id":release.id(),"kind":"objects","type_code":"QUALITY_SPECIMEN"}],"required_properties":[],"depends_on":[]}]});
    let create = request("create_process", "processes", draft.clone(), None);
    let created = services.submit(create.clone(), 0).await.unwrap();
    let first = body(&created)["value"].clone();
    let id = first["id"].as_str().unwrap();
    let revision = first["revision"].as_str().unwrap();
    assert_eq!(first["state"], "draft");
    assert_eq!(
        body(&services.submit(create, 0).await.unwrap()),
        body(&created)
    );
    let publish = request(
        "publish_process",
        id,
        json!({"expected_draft_revision":revision}),
        Some(revision),
    );
    let published = services.submit(publish.clone(), 0).await.unwrap();
    let second = body(&published)["value"].clone();
    assert_eq!(second["state"], "published");
    assert_eq!(second["published_revision"], second["revision"]);
    assert_eq!(
        body(&services.submit(publish, 0).await.unwrap()),
        body(&published)
    );
    assert_eq!(
        serde_json::to_value(services.get("reader", id, Some(revision), 0).await.unwrap()).unwrap(),
        first
    );
    assert!(matches!(
        services
            .submit(
                request("update_process", id, draft.clone(), Some(revision)),
                0
            )
            .await,
        Err(Error::Precondition)
    ));
    let new_revision = second["revision"].as_str().unwrap();
    let mut changed = draft.clone();
    changed["steps"][0]["instructions"] = json!("Measure twice");
    let one = request("update_process", id, changed.clone(), Some(new_revision));
    let two = request("update_process", id, draft.clone(), Some(new_revision));
    let (a, b) = tokio::join!(services.submit(one, 0), services.submit(two, 0));
    assert_ne!(a.is_ok(), b.is_ok());
    let current = services.get("reader", id, None, 0).await.unwrap();
    assert_eq!(
        current.state,
        openmis_contracts::dto::ProcessDefinitionState::Draft
    );
    assert_eq!(
        serde_json::to_value(
            services
                .get("reader", id, Some(new_revision), 0)
                .await
                .unwrap()
        )
        .unwrap(),
        second
    );
    let mut forbidden = request(
        "update_process",
        id,
        changed.clone(),
        Some(&current.revision.0),
    );
    forbidden.principal = "reader".into();
    assert!(matches!(
        services.submit(forbidden, 0).await,
        Err(Error::Forbidden)
    ));
    changed["steps"][0]["property_definitions"] = json!([{"code":"INJECTED"}]);
    assert!(matches!(
        services
            .submit(
                request("update_process", id, changed, Some(&current.revision.0)),
                0
            )
            .await,
        Err(Error::Invalid)
    ));
    // Pending additions can be retained as preview context but never published.
    let mut pending = draft;
    pending["proposal_ids"] = json!(["pending-proposal"]);
    pending["steps"][0]["required_properties"] = json!([{"type":{"schema_release_id":release.id(),"kind":"objects","type_code":"QUALITY_SPECIMEN"},"property_code":"QUALITY_NOTE"}]);
    let mut unknown = pending.clone();
    unknown["proposal_ids"] = json!(["unknown-proposal"]);
    assert!(matches!(
        services
            .submit(
                request("update_process", id, unknown, Some(&current.revision.0)),
                0
            )
            .await,
        Err(Error::NotFound)
    ));
    let receipt = services
        .submit(
            request("update_process", id, pending, Some(&current.revision.0)),
            0,
        )
        .await
        .unwrap();
    let pending_revision = body(&receipt)["value"]["revision"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(matches!(
        services
            .submit(
                request(
                    "publish_process",
                    id,
                    json!({"expected_draft_revision":pending_revision}),
                    Some(&pending_revision)
                ),
                0
            )
            .await,
        Err(Error::PendingProposal)
    ));
    assert_eq!(store.installation().await.unwrap(), before);
    assert_eq!(
        serde_json::to_value(
            services
                .get("reader", id, Some(new_revision), 0)
                .await
                .unwrap()
        )
        .unwrap(),
        second
    );
    assert!(matches!(
        services.get("stranger", id, None, 0).await,
        Err(Error::NotFound)
    ));
    use sqlx::ConnectOptions;
    for role in ["CONTROL_RUNTIME_TEST", "CONTROL_MIGRATION_TEST"] {
        let options: sqlx::postgres::PgConnectOptions =
            std::env::var(format!("OPENMIS_{role}_URL"))
                .unwrap()
                .parse()
                .unwrap();
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(1)
            .connect_with(options.disable_statement_logging())
            .await
            .unwrap();
        for statement in [
            "UPDATE openmis_control.process_revision SET document='{}'::jsonb",
            "DELETE FROM openmis_control.process_revision",
            "UPDATE openmis_control.process SET head=head-1",
        ] {
            assert!(
                sqlx::query(statement).execute(&pool).await.is_err(),
                "{role}: {statement}"
            );
        }
        pool.close().await;
    }
    store.close().await;
}
