//! Controlled sessions and explicit service assembly for governance HTTP tests.
#[path = "../../../../tests/contracts/oidc_fixture.rs"]
#[allow(
    dead_code,
    reason = "Only provider discovery is needed for controlled issued sessions."
)]
pub(crate) mod oidc_fixture;
use super::fixture::*;
use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use openmis_coordination::{
    jobs::{JobLimits, JobQueue},
    sessions::SessionIssue,
};
use openmis_server::{
    auth::{
        sessions::{random_secret, token_digest},
        settings::{AuthConfig, ProviderRegistry},
    },
    config::HttpSettings,
    http::{ServiceState, app},
    review::authority::ReviewMode,
    services::{
        model_preview::ModelPreviewServices,
        model_reads::{ModelReadServices, ModelReadSettings},
    },
};
use serde_json::Value;
use std::{collections::BTreeMap, sync::Arc, time::Duration};
use tower::ServiceExt;
pub const ORIGIN: &str = "https://research.example";
pub async fn state_with_limits(
    f: &Fixture,
    max_request_bytes: usize,
    timeout: u64,
) -> (
    Arc<ServiceState>,
    JobQueue,
    String,
    String,
    oidc_fixture::Fixture,
) {
    let provider = oidc_fixture::Fixture::start().await;
    let root = std::env::temp_dir().join(format!("openmis-model-http-{}", random_secret()));
    std::fs::create_dir(&root).unwrap();
    let path = root.join("auth.toml");
    std::fs::write(
        &path,
        format!(
            r#"origin="{ORIGIN}"
project_authorization=true
project_authorization_users=".*"
session_ttl_seconds=300
[[providers]]
id="model-http"
label="Isolated model HTTP fixture"
kind="oidc"
endpoint="{}"
client_id="fixture-client"
redirect_uri="{}"
allow_loopback_plaintext=true
[[bindings]]
provider_id="model-http"
subject="admin"
native_user_name="fixture_admin"
[[bindings]]
provider_id="model-http"
subject="observer"
native_user_name="fixture_observer"
"#,
            provider.issuer,
            oidc_fixture::REDIRECT
        ),
    )
    .unwrap();
    let config = AuthConfig::load(&path, &BTreeMap::new(), true).unwrap();
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(root).unwrap();
    let mut tokens = Vec::new();
    for (actor, subject) in [(&f.actor, "admin"), (&f.observer, "observer")] {
        let token = random_secret();
        f.store
            .issue_session(
                SessionIssue {
                    id: random_secret(),
                    identity_id: actor.clone(),
                    provider_id: "model-http".into(),
                    provider_subject: subject.into(),
                    mode: "bearer".into(),
                    token_digest: token_digest(&token),
                    csrf_secret: random_secret(),
                    ttl_seconds: 300,
                    identity_expires_at: None,
                },
                config.limits,
            )
            .await
            .unwrap();
        tokens.push(token);
    }
    let mut state = ServiceState::new(
        f.store.installation().await.unwrap().unwrap(),
        HttpSettings {
            bind: "127.0.0.1:0".parse().unwrap(),
            active_requests: 8,
            file_streams: 2,
            request_timeout_seconds: timeout,
            max_request_bytes,
        },
    )
    .unwrap();
    ServiceState::attach_control(&mut state, f.store.clone()).unwrap();
    ServiceState::attach_authentication(
        &mut state,
        ProviderRegistry::connect(config).await.unwrap(),
        f.access.clone(),
    )
    .unwrap();
    ServiceState::attach_model_reads(
        &mut state,
        ModelReadServices::new(
            f.store.clone(),
            f.access.clone(),
            ReviewMode::Fixture,
            ModelReadSettings {
                deadline: Duration::from_secs(30),
                max_concurrent: 2,
                max_response_bytes: BUDGET,
            },
        )
        .unwrap(),
    )
    .unwrap();
    ServiceState::attach_model_previews(
        &mut state,
        Arc::new(
            ModelPreviewServices::new(
                f.store.clone(),
                f.inspector(),
                f.policy(),
                f.verifier(),
                Duration::from_secs(300),
                Duration::from_secs(30),
                2,
            )
            .unwrap(),
        ),
    )
    .unwrap();
    let queue = JobQueue::new(
        f.store.clone(),
        JobLimits {
            max_pending: 16,
            max_running: 2,
            max_request_bytes: 64 * 1024,
            lease_seconds: 30,
        },
    )
    .unwrap();
    ServiceState::attach_model_queue(&mut state, queue.clone()).unwrap();
    (state, queue, tokens.remove(0), tokens.remove(0), provider)
}
pub async fn send(
    app: &Router,
    token: &str,
    method: &str,
    path: &str,
    payload: Option<&Value>,
    headers: &[(&str, &str)],
) -> (StatusCode, axum::http::HeaderMap, Value) {
    let mut request = Request::builder().method(method).uri(path);
    if !token.is_empty() {
        request = request.header("authorization", format!("Bearer {token}"));
    }
    if payload.is_some() {
        request = request.header("content-type", "application/json");
    }
    for (key, value) in headers {
        request = request.header(*key, *value);
    }
    let response = app
        .clone()
        .oneshot(
            request
                .body(payload.map_or_else(Body::empty, |p| Body::from(p.to_string())))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let value =
        serde_json::from_slice(&to_bytes(response.into_body(), BUDGET).await.unwrap()).unwrap();
    (status, headers, value)
}

pub async fn setup(f: &Fixture) -> (Router, JobQueue, String, String, oidc_fixture::Fixture) {
    let (state, queue, admin, observer, provider) = state(f).await;
    (app(state), queue, admin, observer, provider)
}

pub async fn state(
    f: &Fixture,
) -> (
    Arc<ServiceState>,
    JobQueue,
    String,
    String,
    oidc_fixture::Fixture,
) {
    state_with_limits(f, 64 * 1024, 30).await
}
