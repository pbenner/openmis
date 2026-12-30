use super::*;

#[derive(Clone)]
struct MutableAccess {
    readable: Arc<AtomicBool>,
    writable: Arc<AtomicBool>,
}
impl TransferAccess for MutableAccess {
    async fn check_visibility(
        &self,
        _: &str,
        _: &openmis_coordination::transfers::Transfer,
        _: i64,
    ) -> Result<(), Error> {
        if self.readable.load(Ordering::SeqCst) {
            Ok(())
        } else {
            Err(Error::NotFound)
        }
    }
    async fn authorize(
        &self,
        _: &str,
        _: &dto::TransferTarget,
        _: i64,
    ) -> Result<AuthorizedTarget, Error> {
        if !self.writable.load(Ordering::SeqCst) {
            return Err(Error::Precondition);
        }
        Ok(AuthorizedTarget {
            owner: Owner {
                kind: "objects".into(),
                id: "owner".into(),
            },
            resource: "storage-fixture".into(),
        })
    }
}
#[tokio::test]
async fn creation_replay_uses_current_visibility_without_reapplying_old_write_preconditions() {
    let f = isolated::create().await;
    let readable = Arc::new(AtomicBool::new(true));
    let writable = Arc::new(AtomicBool::new(true));
    let api = TransferServices::new(
        f.store.clone(),
        MutableAccess {
            readable: readable.clone(),
            writable: writable.clone(),
        },
        settings(),
    )
    .unwrap();
    let first = api
        .create("alice", "creation-replay-request", &request(), 1000)
        .await
        .unwrap();
    writable.store(false, Ordering::SeqCst);
    let replay = api
        .create("alice", "creation-replay-request", &request(), 1001)
        .await
        .unwrap();
    assert_eq!(first.id, replay.id);
    readable.store(false, Ordering::SeqCst);
    assert!(matches!(
        api.create("alice", "creation-replay-request", &request(), 1001)
            .await,
        Err(Error::NotFound)
    ));
}

fn operation(key: &str) -> openmis_coordination::operation::OperationRequest {
    openmis_coordination::operation::OperationRequest {
        principal: "alice".into(),
        idempotency_key: key.into(),
        identity: openmis_coordination::operation::RequestIdentity {
            operation_id: "create_transfer".into(),
            target: "transfers".into(),
            preconditions: BTreeMap::new(),
            payload: serde_json::to_value(request()).unwrap(),
        },
    }
}
#[tokio::test]
async fn creation_receipt_and_reservation_are_atomic_and_immutable_across_cancellation() {
    use openmis_coordination::{management::ManagementResult, transfers::Create};
    let f = isolated::create().await;
    let api = service(f.store.clone(), Access(Arc::new(AtomicBool::new(true))));
    let req = operation("atomic-creation-request");
    let manifest =
        openmis_server::services::transfers::manifest(&request(), settings().limits).unwrap();
    let bad = f
        .store
        .create_transfer_operation(
            req.clone(),
            Create {
                principal: &req.principal,
                key: &req.idempotency_key,
                identity: &req.identity.payload,
                manifest: &manifest,
                owner: &Owner {
                    kind: "objects".into(),
                    id: "owner".into(),
                },
                resource: "storage-fixture",
                now: 1000,
                lifetime_seconds: 100,
                epoch: 1,
                max_pending: 16,
            },
            |_| {
                Ok(ManagementResult {
                    body: "{}".into(),
                    identity: json!({}),
                })
            },
        )
        .await;
    assert!(matches!(bad, Err(Error::Invalid)));
    assert!(
        f.store
            .transfer_by_key("alice", &req.idempotency_key)
            .await
            .unwrap()
            .is_none()
    );
    assert!(f.store.management_replay(&req).await.unwrap().is_none());
    let first = api.create_operation(req.clone(), 1000).await.unwrap();
    let value: Value = serde_json::from_str(first.operation.result_body.as_ref().unwrap()).unwrap();
    assert_eq!(value["kind"], "transfer");
    assert_eq!(value["value"]["state"], "created");
    let t = f
        .store
        .transfer("alice", value["value"]["id"].as_str().unwrap())
        .await
        .unwrap();
    api.cancel(
        super::stopping::cancel_request(&t, "cancel-created-request"),
        1001,
    )
    .await
    .unwrap();
    let replay = api.create_operation(req.clone(), 1101).await.unwrap();
    assert!(replay.replayed);
    assert_eq!(replay.operation.id, first.operation.id);
    assert_eq!(replay.operation.result_body, first.operation.result_body);
    assert_eq!(
        api.status("alice", &t.id, 1101).await.unwrap().state,
        dto::TransferState::Cancelled
    );
    let mut different = req.clone();
    different.identity.payload["files"][0]["logical_path"] = json!("changed");
    assert!(matches!(
        api.create_operation(different, 1101).await,
        Err(Error::Conflict)
    ));
    let mut other_operation = req;
    other_operation.identity.operation_id = "cancel_transfer".into();
    other_operation.identity.target = format!("transfer:{}", t.id);
    other_operation.identity.payload = json!({});
    assert!(matches!(
        api.cancel(other_operation, 1101).await,
        Err(openmis_coordination::transfers::StopError::Transfer(
            Error::Conflict
        ))
    ));
}
