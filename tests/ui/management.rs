use super::*;
use openmis_contracts::values::Presence;
use openmis_ui::management;

fn handover() -> dto::Handover {
    dto::Handover::from_json(r#"{"id":"transfer/one","revision":"handover:3","target_family":"openmis","epoch":"1","state":"blocked","required_checks":["database_fencing","ownership_activation"],"completed_checks":[],"blocking_reasons":["A writer is still running"],"updated_at":"2026-12-28T10:00:00Z"}"#).unwrap()
}
fn receipt() -> dto::Operation {
    dto::Operation::from_json(&serde_json::json!({"id":"request-one","revision":"2","operation_id":"update_handover","state":"completed","accepted_at":"2026-12-28T10:00:00Z","updated_at":"2026-12-28T10:00:00Z","cancellable":false,"result":{"kind":"handover","value":handover()}}).to_string()).unwrap()
}

#[test]
fn recorded_requests_and_operator_notes_cannot_imply_an_active_writer() {
    let mut handover = handover();
    handover.completed_checks = handover.required_checks.clone();
    assert!(!management::handover_terminal(&handover.state));
    assert!(management::handover_guidance(&handover.state).contains("Keep writes closed"));
    let mut op = receipt();
    assert!(management::outcome_description(&op).contains("request was recorded"));
    assert_eq!(
        management::result_link(&op).unwrap().0,
        "/handovers/transfer%2Fone"
    );
    op.state = dto::OperationState::CommitDecided;
    assert!(management::outcome_description(&op).contains("Cancellation can no longer stop"));
    op.state = dto::OperationState::Recovering;
    assert!(management::outcome_description(&op).contains("Do not repeat"));
    assert!(management::uncertain(&UiError::Timeout));
    assert!(management::uncertain(&UiError::Network));
    op.result = Presence::Missing;
    op.result_pruned = Presence::Present(true);
    op.result_identity = Presence::Present(dto::OperationResultIdentity {
        kind: "handover".into(),
        id: dto::Id("transfer/one".into()),
        revision: Presence::Missing,
    });
    assert_eq!(
        management::result_link(&op).unwrap().0,
        "/handovers/transfer%2Fone"
    );
}
#[tokio::test]
async fn management_transport_replays_exact_key_revision_body_and_csrf_after_uncertain_results() {
    let session = r#"{"id":"session","identity":{"id":"actor","revision":"1","user_name":"admin","display_name":"Administrator","active":true},"expires_at":"2026-12-29T00:00:00Z","mode":"cookie"}"#;
    let transport=Arc::new(Fixture{requests:Mutex::new(vec![]),responses:Mutex::new(VecDeque::from([
        HttpResponse{status:200,headers:BTreeMap::from([("x-csrf-token".into(),"csrf".into())]),body:session.into()},
        HttpResponse{status:503,headers:BTreeMap::new(),body:r#"{"type":"about:blank","title":"Unavailable","status":503,"detail":"Request status is unknown.","code":"temporarily_unavailable","trace_id":"fixture","field_errors":[]}"#.into()},
        HttpResponse{status:202,headers:BTreeMap::new(),body:receipt().to_json().unwrap()},
    ]))});
    let client = Client::new(endpoint("/other/api/v1/"), transport.clone());
    client.get_session().await.unwrap();
    let input = dto::UpdateHandoverRequest {
        action: dto::UpdateHandoverRequestAction::Advance,
        evidence: Presence::Missing,
        reason: Presence::Missing,
    };
    let error = client
        .update_handover(
            "transfer/one",
            "stable-management-key",
            "handover:3",
            &input,
        )
        .await
        .unwrap_err();
    assert!(management::uncertain(&error));
    let op = client
        .update_handover(
            "transfer/one",
            "stable-management-key",
            "handover:3",
            &input,
        )
        .await
        .unwrap();
    assert_eq!(op.id.0, "request-one");
    let requests = transport.requests.lock().unwrap();
    assert_eq!(requests[1].method, "PATCH");
    assert_eq!(
        requests[1].url,
        "https://research.example/other/api/v1/handovers/transfer%2Fone"
    );
    assert_eq!(requests[1].headers, requests[2].headers);
    assert_eq!(requests[1].body, requests[2].body);
    assert_eq!(requests[1].headers["if-match"], "\"handover:3\"");
    assert_eq!(
        requests[1].headers["idempotency-key"],
        "stable-management-key"
    );
    assert_eq!(requests[1].headers["x-csrf-token"], "csrf");
    assert_eq!(
        requests[1].body.as_deref(),
        Some("{\"action\":\"advance\"}")
    );
    assert!(!requests[1].headers.contains_key("authorization"));
}
