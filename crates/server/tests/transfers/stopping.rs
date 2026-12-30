use super::*;
use openmis_coordination::{
    management::ManagementResult,
    operation::{OperationRequest, RequestIdentity},
    transfers::{StopError, StopLimits, Transfer},
};

pub(super) fn cancel_request(t: &Transfer, key: &str) -> OperationRequest {
    OperationRequest {
        principal: t.principal.clone(),
        idempotency_key: key.into(),
        identity: RequestIdentity {
            operation_id: "cancel_transfer".into(),
            target: format!("transfer:{}", t.id),
            payload: json!({}),
            preconditions: BTreeMap::from([(
                "if-match".into(),
                format!("\"{}\"", t.manifest_revision),
            )]),
        },
    }
}
#[tokio::test]
async fn cancellation_receipt_is_atomic_replayable_and_currently_authorized() {
    let f = isolated::create().await;
    let allowed = Arc::new(AtomicBool::new(true));
    let api = service(f.store.clone(), Access(allowed.clone()));
    let t = api
        .create("alice", "stopping-test-request", &request(), 1000)
        .await
        .unwrap();
    let request = cancel_request(&t, "cancel-transfer-request");
    // A renderer failure cannot consume the key, request ABORT, or change state.
    let bad = f
        .store
        .cancel_transfer(
            request.clone(),
            1,
            1001,
            StopLimits {
                max_request_bytes: 65536,
                max_result_bytes: 65536,
            },
            |_, _| {
                Ok(ManagementResult {
                    body: "{}".into(),
                    identity: json!({}),
                })
            },
        )
        .await;
    assert!(matches!(bad, Err(StopError::Transfer(Error::Invalid))));
    assert_eq!(
        f.store.transfer("alice", &t.id).await.unwrap().state,
        State::Created
    );
    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM openmis_control.transfer_stop_intent")
            .fetch_one(&f.admin)
            .await
            .unwrap();
    assert_eq!(count, 0);
    let mut stale = request.clone();
    stale
        .identity
        .preconditions
        .insert("if-match".into(), "\"stale\"".into());
    assert!(matches!(
        api.cancel(stale, 1001).await,
        Err(StopError::Transfer(Error::Precondition))
    ));
    let result = api.cancel(request.clone(), 1001).await.unwrap();
    assert!(!result.replayed);
    let body: Value = serde_json::from_str(result.operation.result_body.as_ref().unwrap()).unwrap();
    assert_eq!(body["value"]["state"], "cancelled");
    assert_eq!(body["value"]["published_resources"], json!([]));
    assert!(body["value"].get("staging_key").is_none());
    assert_eq!(
        api.status("alice", &t.id, 1002).await.unwrap().state,
        dto::TransferState::Cancelled
    );
    let replay = api.cancel(request.clone(), 1200).await.unwrap();
    assert!(replay.replayed);
    assert_eq!(replay.operation.id, result.operation.id);
    assert_eq!(replay.operation.result_body, result.operation.result_body);
    let mut other = request.clone();
    other.principal = "bob".into();
    assert!(matches!(
        api.cancel(other, 1002).await,
        Err(StopError::Transfer(Error::NotFound))
    ));
    allowed.store(false, Ordering::SeqCst);
    assert!(matches!(
        api.cancel(request, 1002).await,
        Err(StopError::Transfer(Error::NotFound))
    ));
    assert!(matches!(
        api.status("alice", &t.id, 1002).await,
        Err(Error::NotFound)
    ));
    for sql in [
        "UPDATE openmis_control.transfer_stop_intent SET reason='expire',receipt_operation_id=NULL WHERE transfer_id=$1",
        "DELETE FROM openmis_control.transfer_stop_intent WHERE transfer_id=$1",
    ] {
        assert!(
            sqlx::query(sqlx::AssertSqlSafe(sql))
                .bind(&t.id)
                .execute(&f.admin)
                .await
                .is_err()
        );
    }
}

#[tokio::test]
async fn expiry_is_idempotent_and_generation_checked() {
    let f = isolated::create().await;
    let api = service(f.store.clone(), Access(Arc::new(AtomicBool::new(true))));
    let t = api
        .create("alice", "expiry-intent-request", &request(), 1000)
        .await
        .unwrap();
    assert!(matches!(
        f.store.expire_transfer("alice", &t.id, 1, 1099).await,
        Err(StopError::Transfer(Error::Precondition))
    ));
    assert!(matches!(
        f.store.expire_transfer("bob", &t.id, 1, 1100).await,
        Err(StopError::Transfer(Error::NotFound))
    ));
    let expired = f
        .store
        .expire_transfer("alice", &t.id, 1, 1100)
        .await
        .unwrap();
    assert_eq!(expired.state, State::Expired);
    assert_eq!(
        f.store
            .expire_transfer("alice", &t.id, 1, 1101)
            .await
            .unwrap()
            .version,
        expired.version
    );
    assert!(matches!(
        api.cancel(cancel_request(&t, "late-cancel-request"), 1101)
            .await,
        Err(StopError::TooLate)
    ));
    sqlx::query("UPDATE openmis_control.installation SET epoch=2 WHERE singleton")
        .execute(&f.admin)
        .await
        .unwrap();
    assert!(matches!(
        f.store.expire_transfer("alice", &t.id, 1, 1101).await,
        Err(StopError::Transfer(Error::StaleOwner))
    ));
}

#[tokio::test]
async fn bounded_expiry_pages_leave_live_progress_resumable() {
    use openmis_server::services::transfer_cleanup::TransferCleanup;
    let f = isolated::create().await;
    let api = service(f.store.clone(), Access(Arc::new(AtomicBool::new(true))));
    let mut ids = Vec::new();
    for i in 0..3 {
        ids.push(
            api.create(
                "alice",
                &format!("expiry-page-request-{i}"),
                &request(),
                1000 + i,
            )
            .await
            .unwrap()
            .id,
        );
    }
    let live = api
        .create("alice", "live-progress-request", &request(), 1050)
        .await
        .unwrap();
    let cleaner = TransferCleanup::new(f.store.clone(), 1, vec![], 1, Duration::from_secs(10))
        .await
        .unwrap();
    let mut cursor = None;
    for remaining in (0..3).rev() {
        let progress = cleaner.expire(1102, cursor, 1).await.unwrap();
        assert_eq!(
            (progress.examined, progress.stopped, progress.retained),
            (1, 1, 0)
        );
        assert_eq!(progress.next.is_some(), remaining > 0);
        cursor = progress.next;
    }
    for id in ids {
        assert_eq!(
            api.status("alice", &id, 1102).await.unwrap().state,
            dto::TransferState::Expired
        );
    }
    assert_eq!(
        api.get("alice", &live.id, 1102).await.unwrap().state,
        State::Created
    );
    assert_eq!(cleaner.expire(1102, None, 256).await.unwrap().examined, 0);
}
