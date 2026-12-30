use openmis_contracts::{Wire, dto};
#[path = "reconcile_models.rs"]
mod reconcile_model_tests;
use openmis_ui::{
    state::{Route, SessionGate},
    transport::{Client, Endpoint, HttpRequest, HttpResponse, Transport, UiError},
};
use std::{
    collections::{BTreeMap, VecDeque},
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex},
};
struct Fixture {
    requests: Mutex<Vec<HttpRequest>>,
    responses: Mutex<VecDeque<HttpResponse>>,
}
impl Transport for Fixture {
    fn send(
        &self,
        request: HttpRequest,
    ) -> Pin<Box<dyn Future<Output = Result<HttpResponse, UiError>>>> {
        self.requests.lock().unwrap().push(request);
        let response = self.responses.lock().unwrap().pop_front().unwrap();
        Box::pin(async move { Ok(response) })
    }
}
fn endpoint(base: &str) -> Endpoint {
    Endpoint::new(base, "https://research.example/login", false).unwrap()
}
#[test]
fn endpoints_are_explicit_independent_and_reject_credential_or_path_injection() {
    let a = endpoint("/first/api/v1/");
    let b = endpoint("https://other.example/api/v1/");
    assert_eq!(
        a.resource(&["operations", "id/with space"], &[]).unwrap(),
        "https://research.example/first/api/v1/operations/id%2Fwith%20space"
    );
    assert_eq!(
        b.resource(&["auth", "session"], &[]).unwrap(),
        "https://other.example/api/v1/auth/session"
    );
    for bad in [
        "https://user:secret@example.com/api/v1/",
        "https://example.com/api/v1/?secret=x",
        "https://example.com/api/v1/#x",
        "file:///etc/passwd",
        "http://example.com/api/v1/",
    ] {
        assert!(Endpoint::new(bad, "https://research.example", false).is_err());
    }
    assert!(a.resource(&[".."], &[]).is_err());
    assert!(a.resource(&["."], &[]).is_err());
    assert!(
        Endpoint::new(
            "http://localhost:3333/api/v1/",
            "http://localhost:3333",
            true
        )
        .is_ok()
    );
}
#[test]
fn routes_and_session_epochs_do_not_reveal_prior_users_data() {
    assert_eq!(
        Route::parse("/operations/a%2Fb"),
        Route::Operation("a/b".into())
    );
    assert_eq!(Route::parse("/operations/a/b"), Route::NotFound);
    assert_eq!(Route::parse("/login/callback"), Route::LoginCallback);
    let mut gate = SessionGate::default();
    let old = gate.begin();
    gate.invalidate();
    assert!(!gate.current(old));
    let fresh = gate.begin();
    assert!(gate.current(fresh));
}
#[tokio::test]
async fn client_uses_cookie_csrf_and_preserves_conditional_cancellation_identity() {
    let session = r#"{"id":"session","identity":{"id":"actor","revision":"1","user_name":"reader","display_name":"Reader","active":true},"expires_at":"2026-12-29T00:00:00Z","mode":"cookie"}"#;
    dto::Session::from_json(session).unwrap();
    let fixture=Arc::new(Fixture{requests:Mutex::new(vec![]),responses:Mutex::new(VecDeque::from([
        HttpResponse{status:200,headers:BTreeMap::from([("x-csrf-token".into(),"csrf-test".into())]),body:session.into()},
        HttpResponse{status:409,headers:BTreeMap::new(),body:r#"{"type":"about:blank","title":"Too late","status":409,"detail":"Already committed.","code":"cancellation_too_late","trace_id":"trace","field_errors":[]}"#.into()},
    ]))});
    let client = Client::new(endpoint("/api/v1/"), fixture.clone());
    client.get_session().await.unwrap();
    let error = client
        .cancel_operation("operation", "stable-cancel-key", "12", None)
        .await
        .unwrap_err();
    assert_eq!(error.code(), "cancellation_too_late");
    let requests = fixture.requests.lock().unwrap();
    assert_eq!(requests[1].headers["x-csrf-token"], "csrf-test");
    assert_eq!(requests[1].headers["if-match"], "\"12\"");
    assert_eq!(requests[1].headers["idempotency-key"], "stable-cancel-key");
    assert_eq!(requests[1].body.as_deref(), Some("{}"));
    assert!(!requests[1].headers.contains_key("authorization"));
}

#[test]
fn management_routes_are_recognized_without_accepting_nested_identifiers() {
    assert_ne!(Route::parse("/compatibility"), Route::NotFound);
    assert_ne!(Route::parse("/handovers/transfer-one"), Route::NotFound);
    assert_eq!(Route::parse("/handovers/a/b"), Route::NotFound);
    assert_eq!(Route::parse("/handovers/%00"), Route::NotFound);
}

#[path = "management.rs"]
mod management_tests;

#[path = "catalog.rs"]
mod catalog_tests;

#[path = "process_editor.rs"]
mod process_editor_tests;

#[path = "proposal_editor.rs"]
mod proposal_editor_tests;

#[path = "model_activation.rs"]
mod model_activation_tests;

#[path = "record_transport.rs"]
mod record_transport_tests;

#[path = "search.rs"]
mod search_tests;

#[path = "file_transport.rs"]
mod file_transport_tests;

#[path = "file_actions.rs"]
mod file_action_tests;

#[path = "transfer_models.rs"]
mod transfer_model_tests;

#[path = "transfer_transport.rs"]
mod transfer_transport_tests;

#[path = "collaboration_models.rs"]
mod collaboration_model_tests;

#[path = "access_models.rs"]
mod access_model_tests;

#[path = "access_transport.rs"]
mod access_transport_tests;
