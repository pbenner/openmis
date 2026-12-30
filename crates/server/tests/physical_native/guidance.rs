//! Setup runs only in a fresh restored native copy. The source schema requires
//! QUALITY_SCORE while native storage leaves it optional, exercising workflow
//! enforcement independently of the native required-property validator.
use super::*;
use openmis_compatibility::openbis_7_0::{
    model_mutations::ModelWriter,
    model_projection::{self, SourceSemantics},
};
use openmis_coordination::operation::{OperationRequest, RequestIdentity};
use openmis_domain::metadata::{bundle::ModelBundle, preview::DefinitionKind};
use openmis_server::services::{
    process_guidance::ProcessGuidance,
    processes::{NativeProcessAccess, ProcessServices},
};
use serde_json::json;
use std::collections::BTreeMap;
#[path = "../../../../tests/support/dataset_catalog.rs"]
mod dataset_catalog;
pub async fn setup(f: &fixture::Fixture, owner: &str) -> (ProcessGuidance, Value) {
    let (manifest, release, document) = fixture::source_fixture::catalog::from_document(
        dataset_catalog::document(),
        "catalog-dataset-fixture-1",
    );
    f.store
        .install_supplied_catalog(&manifest, &[(&release, &document)])
        .await
        .unwrap();
    let bundle: ModelBundle = serde_json::from_str(&document).unwrap();
    let mut desired =
        model_projection::project(&bundle, SourceSemantics::NativeDeclarations).unwrap();
    for d in &mut desired {
        if d.key.kind == DefinitionKind::Assignment {
            d.constraints.required = false;
            d.native["required"] = json!(false);
        }
    }
    let mut tx = f.native.begin().await.unwrap();
    let mut model = ModelWriter::new(f.access.clone(), fixture::BUDGET)
        .unwrap()
        .validate_in(&mut tx, &f.actor, &f.revision().await, desired, vec![])
        .await
        .unwrap();
    model
        .apply_in(&mut tx, "Synthetic guided dataset fixture")
        .await
        .unwrap();
    model.recheck_in(&mut tx, &f.access).await.unwrap();
    tx.commit().await.unwrap();
    let space:String=sqlx::query_scalar("SELECT s.code FROM spaces s JOIN projects p ON p.space_id=s.id JOIN experiments_all e ON e.proj_id=p.id WHERE e.perm_id=$1").bind(owner).fetch_one(&f.native).await.unwrap();
    let reads = ReadSettings {
        max_page_size: 100,
        max_scan: 4096,
        max_native_bytes: 8_388_608,
        deadline: Duration::from_secs(10),
    };
    let services = ProcessServices::new(
        f.store.clone(),
        NativeProcessAccess::new(
            f.native.clone(),
            f.access.clone(),
            f.publication.clone(),
            reads,
        )
        .unwrap(),
        Duration::from_secs(10),
        2,
    )
    .unwrap();
    let request =
        |name: &str, target: String, payload: Value, revision: Option<String>| OperationRequest {
            principal: f.actor.clone(),
            idempotency_key: format!("guided-dataset-{name}"),
            identity: RequestIdentity {
                operation_id: name.into(),
                target: target.clone(),
                payload,
                preconditions: revision
                    .map(|r| BTreeMap::from([(target, r)]))
                    .unwrap_or_default(),
            },
        };
    let draft = json!({"name":"Measurement","purpose":"Guided upload fixture","workspace":{"kind":"spaces","id":space},"schema_release_ids":[release.id()],"proposal_ids":[],"steps":[{"id":"measure","title":"Measure","instructions":"Upload data","responsible_roles":[],"inputs":[],"outputs":[{"schema_release_id":release.id(),"kind":"datasets","type_code":"QUALITY_SPECIMEN"}],"required_properties":[],"depends_on":[]}]});
    let created = services
        .submit(
            request("create_process", "processes".into(), draft, None),
            chrono::Utc::now().timestamp(),
        )
        .await
        .unwrap();
    let created: Value = serde_json::from_str(created.result_body.as_ref().unwrap()).unwrap();
    let p = &created["value"];
    let published = services
        .submit(
            request(
                "publish_process",
                p["id"].as_str().unwrap().into(),
                json!({"expected_draft_revision":p["revision"]}),
                Some(p["revision"].as_str().unwrap().into()),
            ),
            chrono::Utc::now().timestamp(),
        )
        .await
        .unwrap();
    let published: Value = serde_json::from_str(published.result_body.as_ref().unwrap()).unwrap();
    let p = &published["value"];
    let context = json!({"process_id":p["id"],"process_revision":p["revision"],"node_id":"measure","binding_role":"output","binding":p["steps"][0]["outputs"][0]});
    (
        ProcessGuidance::new(
            f.store.clone(),
            BTreeMap::from([(
                bundle.provenance.source_uri.clone(),
                SourceSemantics::NativeDeclarations,
            )]),
        )
        .unwrap(),
        context,
    )
}
