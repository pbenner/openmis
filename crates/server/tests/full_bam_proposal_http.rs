//! Full pinned prepared BAM content over real HTTP/session/control boundaries.
#[path = "bam_catalog_fixture/support.rs"]
mod bam_catalog_fixture;
#[path = "model_activation/fixture.rs"]
#[allow(dead_code, reason = "Shared fixture includes direct activation tests.")]
mod fixture;
#[path = "model_http/support.rs"]
#[allow(dead_code, reason = "Shared setup also supports model/process routes.")]
mod support;
use axum::http::StatusCode;
use openmis_server::{
    auth::sessions::random_secret,
    catalog::{CatalogMode, install_supplied},
    http::{ServiceState, app},
    review::{
        authority::{AuthorityRegistry, ReviewMode},
        verifier::Verifier,
    },
    services::proposals::{NativeProposalAccess, ProposalHttpServices, ProposalServices},
};
use serde_json::json;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use support::send;
#[tokio::test]
async fn full_bam_http_creation_polling_paging_audit_and_package_preserve_every_definition() {
    let started = Instant::now();
    let (path, bundle, manifest) = bam_catalog_fixture::prepared();
    let f = fixture::fixture().await;
    let before = f.revision().await;
    let releases = install_supplied(
        &f.store,
        path.parent().unwrap(),
        &manifest,
        CatalogMode::Fixture,
    )
    .await
    .unwrap();
    let mut authority = f.authority.clone();
    authority.id = manifest.authorities[0].id.clone();
    authority.repository = manifest.authorities[0].repository.clone();
    authority.revision = "bam-http-export-fixture-1".into();
    authority.api_base = format!("{}/api/", authority.repository);
    let verifier = Verifier::new(
        AuthorityRegistry::new(vec![authority], ReviewMode::Fixture).unwrap(),
        f.source.clone(),
    );
    let services = Arc::new(
        ProposalServices::new(
            f.store.clone(),
            NativeProposalAccess::new(f.store.clone(), f.access.clone()),
            Duration::from_secs(60),
            2,
        )
        .unwrap(),
    );
    let (mut state, _queue, admin, observer, _provider) =
        support::state_with_limits(&f, 72 * 1024 * 1024, 120).await;
    ServiceState::attach_proposals(
        &mut state,
        Arc::new(ProposalHttpServices::new(services, verifier, 2).unwrap()),
    )
    .unwrap();
    let http = app(state);
    let draft = json!({"title":"Complete prepared BAM proposal","rationale":"Fixture verifies whole-artifact HTTP transport","base_schema_release_ids":[releases[0].id()],"candidate_bundle":bundle});
    assert!(draft.to_string().len() > 8 * 1024 * 1024);
    let key = random_secret();
    let (status, headers, receipt) = send(
        &http,
        &admin,
        "POST",
        "/api/v1/schema-proposals",
        Some(&draft),
        &[("idempotency-key", &key)],
    )
    .await;
    assert_eq!(
        status,
        StatusCode::ACCEPTED,
        "{}",
        receipt.get("code").unwrap_or(&json!(null))
    );
    let result = &receipt["result"]["value"];
    assert_eq!(result["candidate_bundle"], bundle);
    assert_eq!(result["state"], "draft");
    let location = headers["location"].to_str().unwrap();
    let (status, _, polled) = send(&http, &admin, "GET", location, None, &[]).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "{}",
        polled.get("code").unwrap_or(&json!(null))
    );
    assert_eq!(polled, receipt);
    let (status, _, operations) = send(
        &http,
        &admin,
        "GET",
        "/api/v1/operations?limit=1",
        None,
        &[],
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "{}",
        operations.get("code").unwrap_or(&json!(null))
    );
    assert_eq!(operations["items"][0], receipt);
    drop(operations);
    drop(polled);

    let (status, _, page) = send(
        &http,
        &observer,
        "GET",
        "/api/v1/schema-proposals?limit=1",
        None,
        &[],
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "{}",
        page.get("code").unwrap_or(&json!(null))
    );
    assert_eq!(page["items"][0], *result);
    assert_eq!(page["page"]["has_more"], false);
    let id = result["id"].as_str().unwrap();
    let revision = result["revision"].as_str().unwrap();
    let path = format!("/api/v1/schema-proposals/{id}");
    let (status, _, historical) = send(
        &http,
        &observer,
        "GET",
        &format!("{path}?revision={revision}"),
        None,
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(historical, *result);
    let (status, _, package) = send(
        &http,
        &observer,
        "GET",
        &format!("{path}/review-package"),
        None,
        &[],
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "{}",
        package.get("code").unwrap_or(&json!(null))
    );
    assert_eq!(package["contribution_artifact"], bundle);
    assert_eq!(package["proposal"], *result);
    assert_eq!(f.revision().await, before);
    assert_eq!(f.source.calls.load(std::sync::atomic::Ordering::SeqCst), 0);
    eprintln!(
        "Full BAM HTTP development test elapsed: {:.2}s",
        started.elapsed().as_secs_f64()
    );
    f.close().await;
}
