use super::*;
use openmis_coordination::operation::{
    AdmissionEvidence, OperationLimits, OperationRequest, RequestIdentity,
};
use openmis_server::http::operations::{OperationVisibility, VisibilityError};
use std::{
    future::Future,
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

struct Visibility(AtomicBool);
impl OperationVisibility for Visibility {
    fn visible<'a>(
        &'a self,
        context: &'a openmis_domain::authorization::AccessContext,
        operation: &'a openmis_coordination::operation::OperationRecord,
        now: i64,
    ) -> Pin<Box<dyn Future<Output = Result<bool, VisibilityError>> + Send + 'a>> {
        Box::pin(async move {
            Ok(self.0.load(Ordering::SeqCst)
                && context.identity.valid_at(now)
                && operation
                    .targets
                    .iter()
                    .all(|target| target.starts_with("public-")))
        })
    }
}
pub(super) async fn seed(store: &ControlStore, principal: &str, name: &str) -> String {
    store
        .admit_operation(
            OperationRequest {
                principal: principal.into(),
                idempotency_key: format!("http-operation-{name}"),
                identity: RequestIdentity {
                    operation_id: "update_entity".into(),
                    target: name.into(),
                    payload: json!({}),
                    preconditions: BTreeMap::new(),
                },
            },
            1,
            OperationLimits {
                max_pending: 32,
                max_request_bytes: 4096,
                max_targets: 4,
            },
            || async {
                Ok(AdmissionEvidence {
                    participants: vec![],
                    allocated_ids: vec![],
                    targets: vec![name.into()],
                })
            },
        )
        .await
        .unwrap()
        .operation
        .id
}
#[tokio::test]
async fn receipts_filter_current_access_cancel_idempotently_and_return_typed_pruned_results() {
    let fixture = oidc_fixture::Fixture::start().await;
    let db = isolated::create().await;
    assert!(!db.installation.is_empty());
    let visibility = Arc::new(Visibility(AtomicBool::new(true)));
    let mut state = application_state(&fixture, true, Some(db.store.clone())).await;
    ServiceState::attach_operation_visibility(&mut state, visibility.clone()).unwrap();
    let application = app(state);
    assert_eq!(
        call(&application, "GET", "/operations", Value::Null, &[])
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    let (status,_,bytes)=call(&application,"POST","/auth/sessions",json!({"provider_id":"http-test","mode":"browser_redirect","session_mode":"bearer","redirect_uri":oidc_fixture::REDIRECT}),&[("origin","https://research.example")]).await;
    assert_eq!(status, StatusCode::OK);
    let challenge: Value = serde_json::from_slice(&bytes).unwrap();
    let transient: Value =
        sqlx::query_scalar("SELECT transient FROM openmis_control.login_challenge WHERE id=$1")
            .bind(challenge["challenge_id"].as_str().unwrap())
            .fetch_one(&db.admin)
            .await
            .unwrap();
    fixture.response(&serde_json::from_value(transient).unwrap(), "valid");
    let (status, _, bytes) = call(
        &application,
        "POST",
        "/auth/sessions/complete",
        completion(&challenge),
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let session: Value = serde_json::from_slice(&bytes).unwrap();
    let bearer = format!("Bearer {}", session["access_token"].as_str().unwrap());
    let principal = sqlx::query_scalar::<_, String>(
        "SELECT id::text FROM persons WHERE user_id='fixture_observer'",
    )
    .fetch_one(&pool("LEGACY_REJECTION_TEST").await)
    .await
    .unwrap();
    let first = seed(&db.store, &principal, "public-first").await;
    let hidden = seed(&db.store, &principal, "hidden-target").await;
    let other = seed(&db.store, "another-principal", "public-other").await;
    let second = seed(&db.store, &principal, "public-second").await;
    let auth = [("authorization", bearer.as_str())];
    for id in [&hidden, &other] {
        assert_eq!(
            call(
                &application,
                "GET",
                &format!("/operations/{id}"),
                Value::Null,
                &auth
            )
            .await
            .0,
            StatusCode::NOT_FOUND
        );
    }
    let (status, headers, bytes) = call(
        &application,
        "GET",
        "/operations?limit=1",
        Value::Null,
        &auth,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["cache-control"], "no-store");
    dto::OperationPage::from_json(std::str::from_utf8(&bytes).unwrap()).unwrap();
    let page: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(page["items"][0]["id"], first);
    let cursor = page["page"]["next_cursor"].as_str().unwrap();
    let (status, _, bytes) = call(
        &application,
        "GET",
        &format!("/operations?limit=1&cursor={cursor}"),
        Value::Null,
        &auth,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let page: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(page["items"][0]["id"], second);
    assert_eq!(page["page"]["has_more"], false);
    for query in [
        format!("limit=2&cursor={cursor}"),
        "limit=201".into(),
        "limit=1&limit=2".into(),
        "cursor=forged".into(),
        "state=invalid".into(),
    ] {
        assert_eq!(
            call(
                &application,
                "GET",
                &format!("/operations?{query}"),
                Value::Null,
                &auth
            )
            .await
            .0,
            StatusCode::BAD_REQUEST
        );
    }
    let route = format!("/operations/{first}/cancel");
    let key = "cancel-http-idempotency-key";
    assert_eq!(
        call(
            &application,
            "POST",
            &route,
            json!({}),
            &[("authorization", &bearer), ("idempotency-key", key)]
        )
        .await
        .0,
        StatusCode::PRECONDITION_REQUIRED
    );
    for invalid in ["*", "W/\"1\"", "\"1\",\"2\""] {
        assert_eq!(
            call(
                &application,
                "POST",
                &route,
                json!({}),
                &[
                    ("authorization", &bearer),
                    ("idempotency-key", key),
                    ("if-match", invalid)
                ]
            )
            .await
            .0,
            StatusCode::BAD_REQUEST
        );
    }
    let (_, headers, _) = call(
        &application,
        "GET",
        &format!("/operations/{first}"),
        Value::Null,
        &auth,
    )
    .await;
    let etag = headers["etag"].to_str().unwrap();
    let cancel_headers = [
        ("authorization", bearer.as_str()),
        ("idempotency-key", key),
        ("if-match", etag),
    ];
    let (status, headers, bytes) = call(
        &application,
        "POST",
        &route,
        json!({"reason":"Stop"}),
        &cancel_headers,
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    dto::Operation::from_json(std::str::from_utf8(&bytes).unwrap()).unwrap();
    let receipt: Value = serde_json::from_slice(&bytes).unwrap();
    assert_ne!(receipt["id"], first);
    assert_eq!(receipt["operation_id"], "cancel_operation");
    assert_eq!(receipt["result"]["value"]["state"], "accepted");
    assert_eq!(
        headers["location"],
        format!("/api/v1/operations/{}", receipt["id"].as_str().unwrap())
    );
    let (status, _, bytes) = call(
        &application,
        "POST",
        &route,
        json!({"reason":"Stop"}),
        &cancel_headers,
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert_eq!(
        serde_json::from_slice::<Value>(&bytes).unwrap()["id"],
        receipt["id"]
    );
    assert_eq!(
        call(
            &application,
            "POST",
            &route,
            json!({"reason":"changed"}),
            &cancel_headers
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    visibility.0.store(false, Ordering::SeqCst);
    assert_eq!(
        call(
            &application,
            "POST",
            &route,
            json!({"reason":"Stop"}),
            &cancel_headers
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        call(
            &application,
            "GET",
            headers["location"]
                .to_str()
                .unwrap()
                .strip_prefix("/api/v1")
                .unwrap(),
            Value::Null,
            &auth
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    visibility.0.store(true, Ordering::SeqCst);
    sqlx::query("UPDATE openmis_control.operation SET completed_at=clock_timestamp()-interval '8 days' WHERE id=$1").bind(receipt["id"].as_str().unwrap()).execute(&db.admin).await.unwrap();
    assert_eq!(db.store.prune_operation_results(8).await.unwrap(), 1);
    let (status, _, bytes) = call(
        &application,
        "GET",
        &format!("/operations/{}", receipt["id"].as_str().unwrap()),
        Value::Null,
        &auth,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    dto::Operation::from_json(std::str::from_utf8(&bytes).unwrap()).unwrap();
    let pruned: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(pruned["result_pruned"], true);
    assert_eq!(pruned["result_identity"]["id"], first);
    assert!(pruned.get("result").is_none());
    let (status, _, bytes) = call(
        &application,
        "POST",
        &route,
        json!({"reason":"Stop"}),
        &cancel_headers,
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert_eq!(
        serde_json::from_slice::<Value>(&bytes).unwrap()["result_pruned"],
        true
    );
    db.store
        .record_decision(
            &second,
            1,
            openmis_coordination::decision::DecisionInput {
                outcome: openmis_coordination::operation::Outcome::Commit,
                result_body: Some(json!({"kind":"entity","value":{"id":"fixture"}}).to_string()),
                result_identity: Some(json!({"kind":"entity","id":"fixture"})),
                error_code: None,
                max_result_bytes: 4096,
            },
        )
        .await
        .unwrap();
    let (status, _, bytes) = call(
        &application,
        "POST",
        &format!("/operations/{second}/cancel"),
        json!({}),
        &[
            ("authorization", &bearer),
            ("idempotency-key", "cancel-too-late-key"),
            ("if-match", "\"1\""),
        ],
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(
        serde_json::from_slice::<Value>(&bytes).unwrap()["code"],
        "cancellation_too_late"
    );
    let failed = seed(&db.store, &principal, "public-failed").await;
    db.store
        .record_decision(
            &failed,
            1,
            openmis_coordination::decision::DecisionInput {
                outcome: openmis_coordination::operation::Outcome::Abort,
                result_body: None,
                result_identity: None,
                error_code: Some("fixture_rejected".into()),
                max_result_bytes: 4096,
            },
        )
        .await
        .unwrap();
    // Fixture-only control receipt with an explicitly empty participant set.
    sqlx::query("UPDATE openmis_control.operation SET state='failed',completed_at=clock_timestamp(),error_code='fixture_rejected',revision=revision+1 WHERE id=$1").bind(&failed).execute(&db.admin).await.unwrap();
    let (status, _, bytes) = call(
        &application,
        "GET",
        &format!("/operations/{failed}"),
        Value::Null,
        &auth,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    dto::Operation::from_json(std::str::from_utf8(&bytes).unwrap()).unwrap();
    let failure: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(failure["error"]["code"], "fixture_rejected");
    assert_eq!(failure["cancellable"], false);
    let (status, headers, _) =
        call(&application, "GET", "/operations/%FF", Value::Null, &auth).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(headers["content-type"], "application/problem+json");
    db.admin.close().await;
    db.store.close().await;
}
