use super::*;
use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use openmis_coordination::installation::{ActiveFamily, Installation, WriteMode};
use serde_json::{Value, json};
use tower::ServiceExt;

fn state() -> Arc<ServiceState> {
    ServiceState::new(
        Installation {
            id: "fixture".into(),
            release_manifest: json!({}),
            active_family: ActiveFamily::Openbis,
            epoch: 0,
            mode: WriteMode::ReadOnly,
            admission_open: false,
        },
        crate::config::HttpSettings {
            bind: "127.0.0.1:0".parse().unwrap(),
            active_requests: 2,
            file_streams: 1,
            request_timeout_seconds: 1,
            max_request_bytes: 128,
        },
    )
    .unwrap()
}
async fn body(response: Response) -> Value {
    serde_json::from_slice(&to_bytes(response.into_body(), 65536).await.unwrap()).unwrap()
}

#[tokio::test]
async fn health_is_a_typed_liveness_response() {
    let response = app(state())
        .oneshot(
            Request::builder()
                .uri("/api/v1/health")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let value = body(response).await;
    openmis_contracts::validate("openapi.json#/components/schemas/Health", &value).unwrap();
    assert_eq!(value["status"], "ok");
}
#[tokio::test]
async fn capabilities_require_a_verified_session_context() {
    let application = app(state());
    let response = application
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/capabilities")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    let response = application
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/capabilities")
                .header("Authorization", "Bearer secret-fixture-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    let error = body(response).await;
    assert!(!error.to_string().contains("secret-fixture-token"));
    let mut request = Request::builder()
        .uri("/api/v1/capabilities")
        .body(Body::empty())
        .unwrap();
    request.extensions_mut().insert(VerifiedSession);
    let response = application.oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let value = body(response).await;
    openmis_contracts::validate("openapi.json#/components/schemas/Capabilities", &value).unwrap();
    assert_eq!(value["write_mode"], "read_only");
    assert_eq!(
        value["operations"],
        json!(["get_health", "get_capabilities", "list_auth_providers"])
    );
    assert_eq!(value["features"], json!([]));
}
#[tokio::test]
async fn unknown_routes_and_overload_use_safe_typed_problems() {
    let state = state();
    let application = app(Arc::clone(&state));
    let response = application
        .clone()
        .oneshot(
            Request::builder()
                .uri("/private-token?password=hidden")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(
        response.headers()["content-type"],
        "application/problem+json"
    );
    let value = body(response).await;
    openmis_contracts::validate("openapi.json#/components/schemas/Problem", &value).unwrap();
    assert!(!value.to_string().contains("hidden"));
    let _permits = state.requests.acquire_many(2).await.unwrap();
    let response = application
        .oneshot(
            Request::builder()
                .uri("/api/v1/health")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
}
#[tokio::test]
async fn oversized_requests_are_rejected_before_handlers() {
    let response = app(state())
        .oneshot(
            Request::builder()
                .uri("/api/v1/health")
                .header("Content-Length", "129")
                .body(Body::from(vec![b'x'; 129]))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(body(response).await["code"], "request_too_large");
}

#[tokio::test]
async fn bodies_without_content_length_are_still_bounded_and_methods_are_typed() {
    let application = app(state());
    let response = application
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/health")
                .body(Body::from(vec![b'x'; 129]))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    let response = application
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/health")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
    openmis_contracts::validate(
        "openapi.json#/components/schemas/Problem",
        &body(response).await,
    )
    .unwrap();
}

#[tokio::test]
async fn deadline_cancels_work_and_releases_capacity() {
    let state = state();
    let application = Router::new()
        .route(
            "/slow",
            get(|| async {
                tokio::time::sleep(Duration::from_secs(60)).await;
                "late"
            }),
        )
        .layer(middleware::from_fn_with_state(
            Arc::clone(&state),
            admission,
        ));
    let response = application
        .oneshot(Request::builder().uri("/slow").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body(response).await["code"], "request_deadline_exceeded");
    assert_eq!(state.requests.available_permits(), 2);
}

#[tokio::test]
async fn provider_discovery_advertises_no_unconfigured_provider() {
    let application = app(state());
    let response = application
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/auth/providers")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(body(response).await, json!({"items":[]}));
    let response = application
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/auth/providers")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
}
