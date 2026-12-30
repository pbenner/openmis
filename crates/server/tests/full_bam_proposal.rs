//! Actual pinned BAM artifact through catalog storage and inactive proposal service.
//! Requires its explicitly prepared bundle and an isolated governance database.
use openmis_coordination::{
    control::{ControlStore, DatabaseConfig, initialize},
    operation::{OperationRequest, RequestIdentity},
};
use openmis_domain::{
    authorization::Action,
    catalog::{AuthorityPolicy, CatalogManifest, SuppliedArtifact},
    proposal::Proposal,
};
use openmis_server::{
    catalog::{CatalogMode, install_supplied},
    services::proposals::{Error, ProposalAccess, ProposalServices},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
struct Access;
impl ProposalAccess for Access {
    async fn authorize(
        &self,
        actor: &str,
        _action: Action,
        _proposal: Option<&Proposal>,
        _now: i64,
    ) -> Result<(), Error> {
        if actor == "bam-fixture-steward" {
            Ok(())
        } else {
            Err(Error::Forbidden)
        }
    }
}
fn config(prefix: &str) -> DatabaseConfig {
    let get = |key| {
        std::env::var(format!("OPENMIS_{prefix}_{key}"))
            .expect("Isolated governance fixture required")
    };
    DatabaseConfig::new(get("URL"), get("DATABASE"), get("ROLE"), 4).unwrap()
}
#[tokio::test]
async fn full_prepared_bam_candidate_retains_every_definition_without_activation() {
    let path = PathBuf::from(
        std::env::var_os("OPENMIS_BAM_PREPARED_BUNDLE")
            .expect("Explicit prepared BAM artifact required"),
    );
    assert!(path.is_absolute());
    let document = std::fs::read_to_string(&path).unwrap();
    let evidence: Value =
        serde_json::from_str(include_str!("../../../fixtures/manifests/bam-v0.json")).unwrap();
    assert_eq!(
        format!("{:x}", Sha256::digest(document.as_bytes())),
        evidence["normalization"]["bundle_sha256"]
    );
    let bundle: Value = serde_json::from_str(&document).unwrap();
    let repository = bundle["provenance"]["sourceUri"]
        .as_str()
        .unwrap()
        .to_owned();
    let manifest = CatalogManifest {
        format: "openmis.catalog/1".into(),
        revision: "bam-full-artifact-fixture-1".into(),
        fixture_only: true,
        authorities: vec![AuthorityPolicy {
            id: "bam-maintainers-fixture".into(),
            repository: repository.clone(),
            revision: "fixture-policy-1".into(),
        }],
        releases: vec![SuppliedArtifact {
            provider: "BAM full-artifact fixture".into(),
            package_id: bundle["package"]["id"].as_str().unwrap().into(),
            generation: bundle["package"]["generation"].as_str().unwrap().into(),
            version: bundle["package"]["version"].as_str().unwrap().into(),
            source_repository: repository,
            source_revision: format!(
                "git:{}",
                bundle["provenance"]["sourceCommit"].as_str().unwrap()
            ),
            content_digest: evidence["normalization"]["bundle_sha256"]
                .as_str()
                .unwrap()
                .into(),
            authority_ids: vec!["bam-maintainers-fixture".into()],
            bundle_path: path.file_name().unwrap().to_str().unwrap().into(),
        }],
    };
    let runtime = config("CONTROL_RUNTIME_TEST");
    initialize(&config("CONTROL_MIGRATION_TEST"), runtime.expected_role())
        .await
        .unwrap();
    let store = ControlStore::connect(runtime).await.unwrap();
    store
        .register_installation("catalog-store-fixture", json!({"control_only_test":true}))
        .await
        .unwrap();
    let before = store.installation().await.unwrap();
    let entries = install_supplied(
        &store,
        path.parent().unwrap(),
        &manifest,
        CatalogMode::Fixture,
    )
    .await
    .unwrap();
    let payload = json!({"title":"Full prepared BAM candidate","rationale":"Fixture verifies complete content retention only","base_schema_release_ids":[entries[0].id()],"candidate_bundle":bundle});
    assert!(
        payload.to_string().len() > 4 * 1024 * 1024,
        "Exercise the large model path"
    );
    let service = ProposalServices::new(store.clone(), Access, Duration::from_secs(60), 1).unwrap();
    let request = OperationRequest {
        principal: "bam-fixture-steward".into(),
        idempotency_key: format!(
            "full-bam-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ),
        identity: RequestIdentity {
            operation_id: "create_schema_proposal".into(),
            target: "schema-proposals".into(),
            payload,
            preconditions: BTreeMap::new(),
        },
    };
    let receipt = service.submit(request, 0).await.unwrap();
    let result: Value = serde_json::from_str(receipt.result_body.as_ref().unwrap()).unwrap();
    let value = &result["value"];
    assert_eq!(value["state"], "draft");
    assert_eq!(value["review_evidence"], json!([]));
    for (field, count) in [
        ("entityTypes", 247),
        ("propertyDefinitions", 1447),
        ("propertyAssignments", 4526),
        ("vocabularies", 185),
        ("vocabularyTerms", 5590),
        ("behaviorReferences", 1),
    ] {
        assert_eq!(
            value["candidate_bundle"]["definitions"][field]
                .as_array()
                .unwrap()
                .len(),
            count,
            "{field}"
        );
    }
    let loaded = service
        .get(
            "bam-fixture-steward",
            value["id"].as_str().unwrap(),
            None,
            0,
        )
        .await
        .unwrap();
    assert_eq!(serde_json::to_value(loaded).unwrap(), *value);
    use openmis_server::review::authority::{AuthorityRegistry, ReviewAuthority, ReviewMode};
    let policy = ReviewAuthority {
        id: manifest.authorities[0].id.clone(),
        repository: manifest.authorities[0].repository.clone(),
        revision: "bam-export-fixture-1".into(),
        api_base: format!("{}/api/", manifest.authorities[0].repository),
        repository_id: 17,
        manifest_path: "candidate-identity.json".into(),
        bundle_path: "candidate.bundle.json".into(),
        require_merge: false,
        freshness_seconds: 300,
        timeout_seconds: 10,
        fixture_only: true,
    };
    let registry = AuthorityRegistry::new(vec![policy], ReviewMode::Fixture).unwrap();
    let exported = service
        .export_review_package(
            "bam-fixture-steward",
            value["id"].as_str().unwrap(),
            &registry,
            0,
        )
        .await
        .unwrap();
    let exported = serde_json::to_value(exported).unwrap();
    assert_eq!(exported["contribution_artifact"], value["candidate_bundle"]);
    assert_eq!(exported["proposal"], *value);
    assert_eq!(exported["diff"].as_array().unwrap().len(), 1);
    assert_eq!(exported["diff"][0]["kind"], "equivalent");
    assert_eq!(store.installation().await.unwrap(), before);
    assert!(!entries[0].native_active());
    store.close().await;
}
