#[path = "support/isolated.rs"]
mod isolated;
use openmis_coordination::{
    cancellation::{CancellationError, CancellationRequest},
    decision::DecisionInput,
    operation::{
        AdmissionEvidence, OperationLimits, OperationRequest, OperationState, Outcome,
        RequestIdentity,
    },
};
use serde_json::json;
use std::collections::BTreeMap;

fn limits() -> OperationLimits {
    OperationLimits {
        max_pending: 32,
        max_request_bytes: 4096,
        max_targets: 32,
    }
}
async fn target(
    db: &isolated::IsolatedStore,
    key: &str,
) -> openmis_coordination::operation::OperationRecord {
    db.store
        .admit_operation(
            OperationRequest {
                principal: "actor".into(),
                idempotency_key: format!("target-request-{key}"),
                identity: RequestIdentity {
                    operation_id: "update_entity".into(),
                    target: key.into(),
                    payload: json!({}),
                    preconditions: BTreeMap::new(),
                },
            },
            1,
            limits(),
            || async {
                Ok(AdmissionEvidence {
                    participants: vec![],
                    allocated_ids: vec![],
                    targets: vec![key.into()],
                })
            },
        )
        .await
        .unwrap()
        .operation
}
fn request(op: &openmis_coordination::operation::OperationRecord) -> CancellationRequest {
    CancellationRequest {
        principal: "actor".into(),
        administrator: false,
        target: op.id.clone(),
        expected_revision: op.revision,
        idempotency_key: format!("cancel-{}", op.id),
        reason: Some("User stopped this request".into()),
    }
}
fn commit() -> DecisionInput {
    DecisionInput {
        outcome: Outcome::Commit,
        result_body: Some(json!({"kind":"entity","value":{"id":"example"}}).to_string()),
        result_identity: Some(json!({"kind":"entity","id":"example"})),
        error_code: None,
        max_result_bytes: 4096,
    }
}
#[tokio::test]
async fn cancellation_is_durable_idempotent_and_forces_abort_without_claiming_cleanup() {
    let db = isolated::create().await;
    assert!(!db.installation.is_empty());
    let op = target(&db, "cancel-before-decision").await;
    let request = request(&op);
    let receipt = db
        .store
        .request_cancellation(request.clone(), limits())
        .await
        .unwrap();
    assert_ne!(receipt.operation.id, op.id);
    assert_eq!(receipt.operation.operation_id, "cancel_operation");
    assert_eq!(receipt.operation.state, OperationState::Completed);
    let result: serde_json::Value =
        serde_json::from_str(receipt.operation.result_body.as_ref().unwrap()).unwrap();
    assert_eq!(
        result,
        json!({"kind":"operation_status","value":{"operation_id":op.id,"state":"accepted"}})
    );
    let original = db
        .store
        .operation_for("actor", &op.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(original.state, OperationState::Accepted);
    assert!(original.cancel_requested);
    assert_eq!(original.revision, op.revision + 1);
    assert_eq!(
        db.store
            .request_cancellation(request.clone(), limits())
            .await
            .unwrap()
            .operation
            .id,
        receipt.operation.id
    );
    let mut changed = request.clone();
    changed.reason = None;
    assert!(matches!(
        db.store.request_cancellation(changed, limits()).await,
        Err(CancellationError::Conflict)
    ));
    db.store.record_decision(&op.id, 1, commit()).await.unwrap();
    assert_eq!(
        db.store.decision(&op.id).await.unwrap().unwrap().outcome,
        Outcome::Abort
    );
    assert_eq!(
        db.store
            .request_cancellation(request, limits())
            .await
            .unwrap()
            .operation
            .id,
        receipt.operation.id
    );
    assert!(
        sqlx::query("UPDATE openmis_control.operation SET cancel_requested=false WHERE id=$1")
            .bind(&op.id)
            .execute(&db.admin)
            .await
            .is_err()
    );
    db.admin.close().await;
    db.store.close().await;
}
#[tokio::test]
async fn cancellation_and_commit_serialize_and_principal_preconditions_are_enforced() {
    let db = isolated::create().await;
    let op = target(&db, "authorization").await;
    let mut denied = request(&op);
    denied.principal = "stranger".into();
    assert!(matches!(
        db.store.request_cancellation(denied, limits()).await,
        Err(CancellationError::NotFound)
    ));
    let mut stale = request(&op);
    stale.expected_revision += 1;
    assert!(matches!(
        db.store.request_cancellation(stale, limits()).await,
        Err(CancellationError::Precondition)
    ));
    for i in 0..8 {
        let op = target(&db, &format!("race-{i}")).await;
        let (cancel, decision) = tokio::join!(
            db.store.request_cancellation(request(&op), limits()),
            db.store.record_decision(&op.id, 1, commit())
        );
        decision.unwrap();
        match db.store.decision(&op.id).await.unwrap().unwrap().outcome {
            Outcome::Commit => assert!(matches!(cancel, Err(CancellationError::TooLate))),
            Outcome::Abort => {
                cancel.unwrap();
            }
        }
    }
    db.admin.close().await;
    db.store.close().await;
}
