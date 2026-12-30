//! Proposal snapshots and identity against isolated real PostgreSQL.
#[path = "../../../tests/support/catalog.rs"]
mod fixture;
use openmis_coordination::{
    control::{ControlStore, DatabaseConfig, initialize},
    operation::{OperationRequest, RequestIdentity},
};
use openmis_domain::{authorization::Action, proposal::Proposal};
use openmis_server::services::proposals::{Error, ProposalAccess, ProposalServices};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
struct ReviewSource(Arc<std::sync::atomic::AtomicBool>);
impl openmis_server::review::verifier::SourceReviewer for ReviewSource {
    async fn check(
        &self,
        _: &openmis_server::review::authority::ReviewAuthority,
        _: &openmis_domain::proposal::CandidateIdentity,
        _: &str,
    ) -> Result<
        openmis_server::review::verifier::SourceDecision,
        openmis_server::review::verifier::ReviewError,
    > {
        use openmis_server::review::verifier::{ReviewError, SourceDecision};
        if self.0.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(ReviewError::Unavailable);
        }
        Ok(SourceDecision {
            reviewer_id: "fixture-maintainer:42".into(),
            decision: openmis_domain::proposal::ReviewDecision::Approved,
        })
    }
}
struct Access;
impl ProposalAccess for Access {
    async fn authorize(
        &self,
        actor: &str,
        action: Action,
        proposal: Option<&Proposal>,
        _now: i64,
    ) -> Result<(), Error> {
        if !matches!(actor, "steward" | "reader" | "admin") {
            return Err(Error::NotFound);
        }
        if action != Action::Read
            && (actor == "reader"
                || proposal.is_some_and(|p| p.proposer_id != actor && actor != "admin"))
        {
            return Err(Error::Forbidden);
        }
        Ok(())
    }
}
fn overlapping_source() -> (
    openmis_domain::catalog::CatalogManifest,
    openmis_domain::catalog::CatalogRelease,
    String,
) {
    use sha2::{Digest, Sha256};
    let (mut manifest, _, document) = fixture::fixture();
    let mut bundle: openmis_domain::metadata::bundle::ModelBundle =
        serde_json::from_str(&document).unwrap();
    bundle.package.id.0 = "org.openmis.fixtures.overlapping".into();
    bundle.provenance.source_uri =
        "https://example.invalid/openmis-fixtures/overlapping-model".into();
    let document = serde_json::to_string(&bundle).unwrap();
    manifest.revision = "overlapping-fixture-1".into();
    manifest.authorities[0].id = "other-maintainers".into();
    manifest.authorities[0].repository = bundle.provenance.source_uri.clone();
    let artifact = &mut manifest.releases[0];
    artifact.provider = "Overlapping ownership fixture".into();
    artifact.package_id = bundle.package.id.0.clone();
    artifact.source_repository = bundle.provenance.source_uri.clone();
    artifact.content_digest = format!("{:x}", Sha256::digest(document.as_bytes()));
    artifact.authority_ids = vec!["other-maintainers".into()];
    let release = openmis_domain::catalog::CatalogRelease::supplied(
        &manifest,
        &manifest.releases[0],
        &bundle,
        &manifest.releases[0].content_digest,
    )
    .unwrap();
    (manifest, release, document)
}
fn config(prefix: &str) -> DatabaseConfig {
    let get = |key| {
        std::env::var(format!("OPENMIS_{prefix}_{key}"))
            .expect("Isolated governance fixture required")
    };
    DatabaseConfig::new(get("URL"), get("DATABASE"), get("ROLE"), 4).unwrap()
}
fn request(operation: &str, id: &str, payload: Value, revision: Option<&str>) -> OperationRequest {
    OperationRequest {
        principal: "steward".into(),
        idempotency_key: format!(
            "proposal-test-{}",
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
fn value(receipt: openmis_coordination::operation::OperationRecord) -> Value {
    serde_json::from_str::<Value>(receipt.result_body.as_ref().unwrap()).unwrap()["value"].clone()
}
#[tokio::test]
async fn proposal_audit_and_candidate_identity_preserve_authority_without_activation() {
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
    let (other_manifest, other_release, other_document) = overlapping_source();
    store
        .install_supplied_catalog(&other_manifest, &[(&other_release, &other_document)])
        .await
        .unwrap();
    let before = store.installation().await.unwrap();
    let service =
        Arc::new(ProposalServices::new(store.clone(), Access, Duration::from_secs(30), 2).unwrap());
    let draft = json!({"title":"Add context","rationale":"Explain measurements","base_schema_release_ids":[release.id()],"candidate_bundle":serde_json::from_str::<Value>(&document).unwrap()});
    let create = request(
        "create_schema_proposal",
        "schema-proposals",
        draft.clone(),
        None,
    );
    let first = value(service.submit(create.clone(), 0).await.unwrap());
    assert_eq!(first, value(service.submit(create, 0).await.unwrap()));
    assert_eq!(first["state"], "draft");
    assert_eq!(first["review_evidence"], json!([]));
    for authority in ["other-maintainers", "quality-maintainers"] {
        assert!(
            first["authority_ids"]
                .as_array()
                .unwrap()
                .contains(&json!(authority))
        );
    }
    let id = first["id"].as_str().unwrap();
    let revision = first["revision"].as_str().unwrap();
    let mut renamed = draft.clone();
    renamed["title"] = json!("Better explanation");
    let second = value(
        service
            .submit(
                request(
                    "update_schema_proposal",
                    id,
                    renamed.clone(),
                    Some(revision),
                ),
                0,
            )
            .await
            .unwrap(),
    );
    assert_ne!(second["revision"], first["revision"]);
    assert_eq!(second["candidate_revision"], first["candidate_revision"]);
    renamed["candidate_bundle"]["package"]["id"] = json!("org.local.quality-extension");
    let third = value(
        service
            .submit(
                request(
                    "update_schema_proposal",
                    id,
                    renamed,
                    second["revision"].as_str(),
                ),
                0,
            )
            .await
            .unwrap(),
    );
    assert_ne!(third["candidate_revision"], second["candidate_revision"]);
    assert_eq!(third["authority_ids"], first["authority_ids"]);
    assert_eq!(third["state"], "draft");
    assert_eq!(
        serde_json::to_value(service.get("reader", id, Some(revision), 0).await.unwrap()).unwrap(),
        first
    );
    assert!(matches!(
        service
            .submit(
                request("update_schema_proposal", id, draft.clone(), Some(revision)),
                0
            )
            .await,
        Err(Error::Precondition)
    ));
    let mut forged = draft.clone();
    forged["approved"] = json!(true);
    assert!(matches!(
        service
            .submit(
                request("create_schema_proposal", "schema-proposals", forged, None),
                0
            )
            .await,
        Err(Error::Invalid)
    ));
    let mut denied = request(
        "update_schema_proposal",
        id,
        draft.clone(),
        third["revision"].as_str(),
    );
    denied.principal = "reader".into();
    assert!(matches!(
        service.submit(denied, 0).await,
        Err(Error::Forbidden)
    ));
    let mut rebased = draft.clone();
    rebased["base_schema_release_ids"] = json!([other_release.id()]);
    rebased["candidate_bundle"]["package"]["id"] = json!("org.local.quality-extension");
    let fourth = value(
        service
            .submit(
                request(
                    "update_schema_proposal",
                    id,
                    rebased,
                    third["revision"].as_str(),
                ),
                0,
            )
            .await
            .unwrap(),
    );
    assert_eq!(fourth["candidate_digest"], third["candidate_digest"]);
    assert_ne!(fourth["candidate_revision"], third["candidate_revision"]);
    assert_eq!(fourth["authority_ids"], first["authority_ids"]);
    // Both independent source owners must approve. No caller assertion is proof.
    use openmis_server::review::{
        authority::{AuthorityRegistry, ReviewAuthority, ReviewMode},
        verifier::Verifier,
    };
    let policies: Vec<_> = [&manifest, &other_manifest]
        .into_iter()
        .map(|m| ReviewAuthority {
            id: m.authorities[0].id.clone(),
            repository: m.authorities[0].repository.clone(),
            revision: "review-fixture-1".into(),
            api_base: format!("{}/api/", m.authorities[0].repository),
            repository_id: 17,
            manifest_path: "candidate-identity.json".into(),
            bundle_path: "candidate.bundle.json".into(),
            require_merge: false,
            freshness_seconds: 300,
            timeout_seconds: 10,
            fixture_only: true,
        })
        .collect();
    let uris: Vec<_> = policies
        .iter()
        .map(|p| format!("{}/pull/7#pullrequestreview-11", p.repository))
        .collect();
    let outage = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let registry = AuthorityRegistry::new(policies, ReviewMode::Fixture).unwrap();
    let verifier = Verifier::new(registry.clone(), ReviewSource(outage.clone()));
    let review_payload =
        json!({"candidate_revision":fourth["candidate_revision"], "evidence_uris":uris});
    let mut partial_payload = review_payload.clone();
    partial_payload["evidence_uris"] = json!([uris[0]]);
    let partial = value(
        service
            .check_reviews(
                request(
                    "check_schema_proposal_review",
                    id,
                    partial_payload,
                    fourth["revision"].as_str(),
                ),
                &verifier,
                0,
            )
            .await
            .unwrap(),
    );
    assert_eq!(partial["state"], "in_review");
    let check = request(
        "check_schema_proposal_review",
        id,
        review_payload.clone(),
        partial["revision"].as_str(),
    );
    let approved = value(
        service
            .check_reviews(check.clone(), &verifier, 0)
            .await
            .unwrap(),
    );
    assert_eq!(approved["state"], "approved");
    assert_eq!(approved["candidate_revision"], fourth["candidate_revision"]);
    assert_eq!(approved["review_evidence"].as_array().unwrap().len(), 2);
    use openmis_contracts::{Wire, dto};
    use openmis_server::services::model_source;
    let approved_source=dto::ApprovedSchemaSource::from_json(&json!({"kind":"approved_proposal","proposal_id":id,"candidate_revision":approved["candidate_revision"]}).to_string()).unwrap();
    let resolved = model_source::resolve(&store, &verifier, &approved_source)
        .await
        .unwrap();
    assert_eq!(
        resolved.bundle_revision(),
        approved["candidate_revision"].as_str().unwrap()
    );
    assert_eq!(resolved.review_evidence().len(), 2);
    let baseline_source = dto::ApprovedSchemaSource::from_json(
        &json!({"kind":"catalog_release","schema_release_id":release.id()}).to_string(),
    )
    .unwrap();
    let baseline = model_source::resolve(&store, &verifier, &baseline_source)
        .await
        .unwrap();
    assert_eq!(baseline.bundle_revision(), release.id());
    let production_policies = registry
        .policies()
        .cloned()
        .map(|mut p| {
            p.fixture_only = false;
            let mut api = url::Url::parse(&p.repository).unwrap();
            api.set_path("/api/v3/");
            p.api_base = api.into();
            p
        })
        .collect();
    let production = Verifier::new(
        AuthorityRegistry::new(production_policies, ReviewMode::Production).unwrap(),
        ReviewSource(outage.clone()),
    );
    assert!(
        model_source::resolve(&store, &production, &baseline_source)
            .await
            .is_err(),
        "Fixture-only catalog content cannot become a production activation source"
    );
    let stale_source=dto::ApprovedSchemaSource::from_json(&json!({"kind":"approved_proposal","proposal_id":id,"candidate_revision":"candidate:changed"}).to_string()).unwrap();
    assert!(
        model_source::resolve(&store, &verifier, &stale_source)
            .await
            .is_err()
    );
    outage.store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(
        model_source::resolve(&store, &verifier, &approved_source)
            .await
            .is_err()
    );
    assert!(
        model_source::resolve(&store, &verifier, &baseline_source)
            .await
            .is_ok()
    );
    // A replay returns its permanent receipt; a fresh check must contact sources.
    assert_eq!(
        approved,
        value(service.check_reviews(check, &verifier, 0).await.unwrap())
    );
    let unavailable = value(
        service
            .check_reviews(
                request(
                    "check_schema_proposal_review",
                    id,
                    review_payload.clone(),
                    approved["revision"].as_str(),
                ),
                &verifier,
                0,
            )
            .await
            .unwrap(),
    );
    assert_eq!(unavailable["state"], "in_review");
    outage.store(false, std::sync::atomic::Ordering::SeqCst);
    assert!(
        model_source::resolve(&store, &verifier, &approved_source)
            .await
            .is_err(),
        "An unapproved current state is not an activation source"
    );
    let exported = serde_json::to_value(
        service
            .export_review_package("reader", id, &registry, 0)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(exported["proposal"], unavailable);
    assert_eq!(
        exported["contribution_artifact"],
        unavailable["candidate_bundle"]
    );
    assert!(matches!(
        service
            .export_review_package("stranger", id, &registry, 0)
            .await,
        Err(Error::NotFound)
    ));
    assert_eq!(
        serde_json::to_value(service.get("reader", id, None, 0).await.unwrap()).unwrap(),
        unavailable
    );
    assert!(
        unavailable["review_evidence"]
            .as_array()
            .unwrap()
            .iter()
            .all(|f| f["verification_state"] == "unavailable" && f["verified_at"].is_null())
    );
    assert_eq!(
        serde_json::to_value(
            service
                .get("reader", id, approved["revision"].as_str(), 0)
                .await
                .unwrap()
        )
        .unwrap(),
        approved
    );
    let mut forged = review_payload.clone();
    forged["approved"] = true.into();
    assert!(matches!(
        service
            .check_reviews(
                request(
                    "check_schema_proposal_review",
                    id,
                    forged,
                    unavailable["revision"].as_str()
                ),
                &verifier,
                0
            )
            .await,
        Err(Error::Invalid)
    ));
    let mut denied = request(
        "check_schema_proposal_review",
        id,
        review_payload.clone(),
        unavailable["revision"].as_str(),
    );
    denied.principal = "reader".into();
    assert!(matches!(
        service.check_reviews(denied, &verifier, 0).await,
        Err(Error::Forbidden)
    ));
    assert!(matches!(
        service
            .check_reviews(
                request(
                    "check_schema_proposal_review",
                    id,
                    review_payload.clone(),
                    fourth["revision"].as_str()
                ),
                &verifier,
                0
            )
            .await,
        Err(Error::Precondition)
    ));
    let mut stale_candidate = review_payload;
    stale_candidate["candidate_revision"] = "candidate:stale".into();
    assert!(matches!(
        service
            .check_reviews(
                request(
                    "check_schema_proposal_review",
                    id,
                    stale_candidate,
                    unavailable["revision"].as_str()
                ),
                &verifier,
                0
            )
            .await,
        Err(Error::Precondition)
    ));
    // Real persisted proposal lookup supplies only inactive draft-preview artifacts.
    use openmis_server::services::processes::ProposalPreviews;
    let previews = service.load("reader", &[id.to_owned()]).await.unwrap();
    assert_eq!(previews.len(), 1);
    assert_eq!(previews[0].base_release_ids, [other_release.id()]);
    assert!(service.load("stranger", &[id.to_owned()]).await.is_err());
    assert_eq!(store.installation().await.unwrap(), before);
    assert_eq!(
        store.catalog_document(release.id()).await.unwrap(),
        Some(document)
    );
    use sqlx::ConnectOptions;
    let options: sqlx::postgres::PgConnectOptions =
        std::env::var("OPENMIS_CONTROL_MIGRATION_TEST_URL")
            .unwrap()
            .parse()
            .unwrap();
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(1)
        .connect_with(options.disable_statement_logging())
        .await
        .unwrap();
    assert!(
        sqlx::query("UPDATE openmis_control.schema_proposal_revision SET document='{}'")
            .execute(&pool)
            .await
            .is_err()
    );
    assert!(
        sqlx::query("UPDATE openmis_control.schema_proposal SET head=head-1")
            .execute(&pool)
            .await
            .is_err()
    );
    let owners: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM openmis_control.catalog_definition_owner WHERE release_id=$1",
    )
    .bind(release.id())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(owners >= 4);
    pool.close().await;
    store.close().await;
}
