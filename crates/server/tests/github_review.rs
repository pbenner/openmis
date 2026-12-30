//! Read-only GitHub protocol verification against a controlled local source.
#[path = "../../../tests/support/review.rs"]
mod fixture;
use axum::{
    Router,
    extract::{Request, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use openmis_domain::proposal::ReviewDecision;
use openmis_server::review::{
    authority::{AuthorityRegistry, ReviewMode},
    github::GithubReviewer,
    verifier::{ReviewError, SourceReviewer},
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicU8, AtomicUsize, Ordering},
    },
};
#[derive(Clone)]
struct Source {
    mode: Arc<AtomicU8>,
    heads: Arc<AtomicUsize>,
    requests: Arc<AtomicUsize>,
    candidate: String,
    bundle: String,
}
async fn api(State(source): State<Source>, request: Request) -> Response {
    source.requests.fetch_add(1, Ordering::SeqCst);
    if request.method() != axum::http::Method::GET
        || request
            .headers()
            .get("X-GitHub-Api-Version")
            .and_then(|v| v.to_str().ok())
            != Some("2026-03-10")
    {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let mode = source.mode.load(Ordering::SeqCst);
    if mode == 8 {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    if mode == 9 {
        return (StatusCode::FOUND, [("Location", "/unexpected-redirect")]).into_response();
    }
    let path = request.uri().path();
    let commit = "c".repeat(40);
    if path.ends_with("/pulls/7") {
        let count = source.heads.fetch_add(1, Ordering::SeqCst);
        return axum::Json(json!({"number":7,"merged":mode>=13,"merge_commit_sha":if mode>=13{json!("e".repeat(40))}else{Value::Null},"state":if mode>=13{"closed"}else{"open"},"base":{"repo":{"id":if mode==3{999}else{17},"full_name":"openmis-fixtures/quality-model"}},"head":{"sha":if mode==10 && count>0{"d".repeat(40)}else{commit},"repo":{"id":19,"full_name":"contributor/quality-model"}}})).into_response();
    }
    if path.ends_with("/pulls/7/reviews") {
        let state = if mode == 1 {
            "DISMISSED"
        } else if mode == 11 {
            "PENDING"
        } else {
            "APPROVED"
        };
        let mut reviews = vec![
            json!({"id":11,"user":{"login":"reviewer","id":42,"type":"User"},"state":state,"commit_id":if mode==4{"d".repeat(40)}else{commit.clone()},"submitted_at":if mode==11{Value::Null}else{json!("2026-01-01T00:00:00Z")}}),
        ];
        if mode == 7 {
            reviews.push(json!({"id":12,"user":{"login":"reviewer","id":42,"type":"User"},"state":"CHANGES_REQUESTED","commit_id":commit,"submitted_at":"2026-01-02T00:00:00Z"}));
        }
        return axum::Json(reviews).into_response();
    }
    if path.ends_with("/collaborators/reviewer/permission") {
        return axum::Json(json!({"permission":if mode==2{"read"}else{"write"},"user":{"id":if mode==12{900}else{42},"login":"reviewer"}})).into_response();
    }
    let merged_artifact = path.starts_with("/repos/openmis-fixtures/quality-model/contents/");
    if path.starts_with("/repos/contributor/quality-model/contents/") || merged_artifact {
        let commit = if merged_artifact {
            "e".repeat(40)
        } else {
            commit
        };
        if request
            .headers()
            .get("Accept")
            .and_then(|h| h.to_str().ok())
            != Some("application/vnd.github.raw+json")
            || request.uri().query() != Some(&format!("ref={commit}"))
        {
            return StatusCode::BAD_REQUEST.into_response();
        }
        if path.ends_with("candidate-identity.json") {
            let mut identity: Value = serde_json::from_str(&source.candidate).unwrap();
            if mode == 6 {
                identity["digest"] = json!("0".repeat(64));
            }
            return identity.to_string().into_response();
        }
        if path.ends_with("candidate.bundle.json") {
            let mut bundle: Value = serde_json::from_str(&source.bundle).unwrap();
            if mode == 5 || mode == 14 && merged_artifact {
                bundle["package"]["description"]["default"] = json!("changed after approval");
            }
            return bundle.to_string().into_response();
        }
    }
    StatusCode::NOT_FOUND.into_response()
}
#[tokio::test]
async fn source_identity_exact_artifacts_current_permission_and_revocation_are_checked() {
    let (proposal, _, mut authority) = fixture::fixture_proposal();
    let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    authority.api_base = format!("http://{}/", listener.local_addr().unwrap());
    let state = Source {
        mode: Arc::new(AtomicU8::new(0)),
        heads: Arc::new(AtomicUsize::new(0)),
        requests: Arc::new(AtomicUsize::new(0)),
        candidate: serde_json::to_string(&proposal.candidate).unwrap(),
        bundle: serde_json::to_string(&proposal.draft.candidate_bundle).unwrap(),
    };
    let router = Router::new().fallback(api).with_state(state.clone());
    let handle = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let registry = AuthorityRegistry::new(vec![authority.clone()], ReviewMode::Fixture).unwrap();
    let source = GithubReviewer::new(&registry, BTreeMap::new()).unwrap();
    let uri = format!("{}/pull/7#pullrequestreview-11", authority.repository);
    let approved = source
        .check(&authority, &proposal.candidate, &uri)
        .await
        .unwrap();
    assert_eq!(approved.decision, ReviewDecision::Approved);
    assert_eq!(approved.reviewer_id, "github-user:42");
    for mode in 1..=12 {
        state.mode.store(mode, Ordering::SeqCst);
        state.heads.store(0, Ordering::SeqCst);
        let decision = source.check(&authority, &proposal.candidate, &uri).await;
        assert!(
            !decision.is_ok_and(|d| d.decision == ReviewDecision::Approved),
            "mode {mode}"
        );
    }
    authority.require_merge = true;
    let merged_registry =
        AuthorityRegistry::new(vec![authority.clone()], ReviewMode::Fixture).unwrap();
    let merged_source = GithubReviewer::new(&merged_registry, BTreeMap::new()).unwrap();
    for (mode, expected) in [(0, false), (13, true), (14, false)] {
        state.mode.store(mode, Ordering::SeqCst);
        assert_eq!(
            merged_source
                .check(&authority, &proposal.candidate, &uri)
                .await
                .is_ok_and(|d| d.decision == ReviewDecision::Approved),
            expected
        );
    }
    authority.require_merge = false;
    let before = state.requests.load(Ordering::SeqCst);
    assert!(matches!(
        source
            .check(
                &authority,
                &proposal.candidate,
                &format!("{}/pull/7#not-a-review", authority.repository)
            )
            .await,
        Err(ReviewError::Rejected)
    ));
    assert_eq!(state.requests.load(Ordering::SeqCst), before);
    handle.abort();
}
