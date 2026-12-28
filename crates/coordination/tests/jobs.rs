#[path = "support/isolated.rs"]
mod isolated;
use openmis_coordination::{
    jobs::{JobError, JobLimits, JobQueue, JobState, Submission},
    operation::{OperationRequest, RequestIdentity},
};
use serde_json::json;
use std::collections::BTreeMap;

fn limits() -> JobLimits {
    JobLimits {
        max_pending: 4,
        max_running: 2,
        max_request_bytes: 4096,
        lease_seconds: 30,
    }
}
fn request(key: &str) -> OperationRequest {
    OperationRequest {
        principal: "queue-fixture".into(),
        idempotency_key: format!("request-key-{key}"),
        identity: RequestIdentity {
            operation_id: "update_entity".into(),
            target: key.into(),
            payload: json!({"value":1}),
            preconditions: BTreeMap::new(),
        },
    }
}
fn job(submission: Submission) -> openmis_coordination::jobs::JobRecord {
    match submission {
        Submission::Job(job) => job,
        _ => panic!("fresh request must enter the durable admission queue"),
    }
}
#[tokio::test]
async fn queued_receipts_are_scoped_cancellable_and_keep_identity_after_body_pruning() {
    use openmis_coordination::{
        cancellation::{CancellationError, CancellationRequest},
        inspection::{OperationScope, PublicOperation, PublicOperationQuery},
        operation::{OperationLimits, OperationState},
    };
    let db = isolated::create().await;
    let queue = JobQueue::new(db.store.clone(), limits()).unwrap();
    let input = request("public-queued");
    let scope = OperationScope {
        principal: input.principal.clone(),
        administrator: false,
    };
    let queued = job(queue
        .submit_visible(input.clone(), vec!["record:objects:5:known".into()])
        .await
        .unwrap());
    let receipt = db
        .store
        .inspect_queued_request(&scope, &queued.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(receipt.state(), "queued");
    assert_eq!(receipt.revision(), "q:1");
    assert_eq!(receipt.target, input.identity.target);
    assert_eq!(receipt.visibility_targets, vec!["record:objects:5:known"]);
    let other = OperationScope {
        principal: "other-principal".into(),
        administrator: false,
    };
    assert!(
        db.store
            .inspect_queued_request(&other, &queued.id)
            .await
            .unwrap()
            .is_none()
    );
    let query = PublicOperationQuery {
        scope: scope.clone(),
        state: Some("queued".into()),
        limit: 1,
    };
    assert_eq!(
        db.store
            .public_operation_candidates(&query, None, 2)
            .await
            .unwrap(),
        vec![queued.id.clone()]
    );
    let claim = queue
        .claim(1, "queue-receipt-worker", &["update_entity".into()])
        .await
        .unwrap()
        .unwrap();
    let receipt = db
        .store
        .inspect_queued_request(&scope, &queued.id)
        .await
        .unwrap()
        .unwrap();
    let mut cancel = CancellationRequest {
        principal: scope.principal.clone(),
        administrator: false,
        target: queued.id.clone(),
        expected_revision: 1,
        idempotency_key: "queued-cancel-request-key".into(),
        reason: Some("Stop before validation".into()),
    };
    let limits = OperationLimits {
        max_pending: 8,
        max_request_bytes: 4096,
        max_targets: 64,
    };
    assert_eq!(
        db.store
            .request_queued_cancellation(cancel.clone(), limits)
            .await
            .unwrap_err(),
        CancellationError::Precondition
    );
    cancel.expected_revision = receipt.job.revision;
    let completed = db
        .store
        .request_queued_cancellation(cancel.clone(), limits)
        .await
        .unwrap();
    assert_eq!(completed.operation.state, OperationState::Completed);
    assert_eq!(
        db.store
            .request_queued_cancellation(cancel.clone(), limits)
            .await
            .unwrap()
            .operation
            .id,
        completed.operation.id
    );
    cancel.reason = Some("Changed input under same key".into());
    assert_eq!(
        db.store
            .request_queued_cancellation(cancel, limits)
            .await
            .unwrap_err(),
        CancellationError::Conflict
    );
    assert!(matches!(
        queue.heartbeat(&claim, None).await,
        Err(JobError::StaleClaim)
    ));
    assert!(
        queue
            .claim(1, "other-worker", &["update_entity".into()])
            .await
            .unwrap()
            .is_none()
    );
    let final_receipt = db
        .store
        .inspect_queued_request(&scope, &queued.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(final_receipt.state(), "cancelled");
    assert_eq!(final_receipt.visibility_targets, receipt.visibility_targets);
    assert!(
        matches!(db.store.inspect_public_operation(&scope,&queued.id,4096).await.unwrap(),Some(PublicOperation::Queued(r)) if r.state()=="cancelled")
    );
    let (body,operations):(Option<String>,i64)=sqlx::query_as("SELECT request_body,(SELECT count(*) FROM openmis_control.operation WHERE id=$1) FROM openmis_control.job WHERE id=$1").bind(&queued.id).fetch_one(&db.admin).await.unwrap();
    assert!(body.is_none());
    assert_eq!(
        operations, 0,
        "Cancellation must not fabricate native intent"
    );
    assert_eq!(job(queue.submit(input).await.unwrap()).id, queued.id);
    assert!(
        sqlx::query("UPDATE openmis_control.job SET visibility_targets='[]' WHERE id=$1")
            .bind(&queued.id)
            .execute(&db.admin)
            .await
            .is_err()
    );
}
#[tokio::test]
async fn queue_replicas_share_capacity_identity_and_principal_scoping() {
    let db = isolated::create().await;
    assert!(!db.installation.is_empty());
    let mut budget = limits();
    budget.max_pending = 1;
    let a = JobQueue::new(db.store.clone(), budget).unwrap();
    let b = JobQueue::new(db.store.clone(), budget).unwrap();
    let request = request("shared");
    let (a_result, b_result) = tokio::join!(a.submit(request.clone()), b.submit(request.clone()));
    let first = job(a_result.unwrap());
    let replay = job(b_result.unwrap());
    assert_eq!(first.id, replay.id);
    assert_eq!(first.state, JobState::Queued);
    assert!(
        a.get_for("another-principal", &first.id)
            .await
            .unwrap()
            .is_none()
    );
    let mut changed = request.clone();
    changed.identity.payload = json!({"value":2});
    assert!(matches!(a.submit(changed).await, Err(JobError::Conflict)));
    let mut another = request.clone();
    another.principal = "another-principal".into();
    assert!(matches!(a.submit(another).await, Err(JobError::Capacity)));
    assert_eq!(job(a.submit(request).await.unwrap()).id, first.id);
    budget.max_request_bytes = 1;
    let reduced = JobQueue::new(db.store.clone(), budget).unwrap();
    assert_eq!(
        job(reduced.submit(self::request("shared")).await.unwrap()).id,
        first.id
    );
    db.admin.close().await;
    db.store.close().await;
}
#[tokio::test]
async fn expired_leases_cannot_be_renewed_or_reclaimed_without_physical_fencing() {
    let db = isolated::create().await;
    let queue = JobQueue::new(db.store.clone(), limits()).unwrap();
    let job = job(queue.submit(request("expired")).await.unwrap());
    let kinds = vec!["update_entity".into()];
    let (a, b) = tokio::join!(
        queue.claim(1, "worker-a", &kinds),
        queue.claim(1, "worker-b", &kinds)
    );
    let a = a.unwrap();
    let b = b.unwrap();
    assert_eq!(usize::from(a.is_some()) + usize::from(b.is_some()), 1);
    let claim = a.or(b).unwrap();
    assert_eq!(claim.attempt(), 1);
    queue.heartbeat(&claim, Some(3000)).await.unwrap();
    assert!(matches!(
        queue.heartbeat(&claim, Some(2000)).await,
        Err(JobError::Conflict)
    ));
    assert!(matches!(
        queue.finish(&claim).await,
        Err(JobError::Conflict)
    ));
    sqlx::query("UPDATE openmis_control.job SET lease_until=clock_timestamp()-interval '1 second' WHERE id=$1").bind(&job.id).execute(&db.admin).await.unwrap();
    assert!(matches!(
        queue.heartbeat(&claim, None).await,
        Err(JobError::StaleClaim)
    ));
    assert!(queue.claim(1, "worker-c", &kinds).await.unwrap().is_none());
    assert!(matches!(
        queue.reclaim_fenced(1).await,
        Err(JobError::StaleClaim)
    ));
    sqlx::query("UPDATE openmis_control.installation SET mode='blocked',epoch=2 WHERE singleton")
        .execute(&db.admin)
        .await
        .unwrap();
    assert!(matches!(
        queue.reclaim_fenced(2).await,
        Err(JobError::StaleClaim)
    ));
    assert!(sqlx::query("UPDATE openmis_control.job SET epoch=2,owner=NULL,lease_until=NULL,state='queued' WHERE id=$1").bind(&job.id).execute(&db.admin).await.is_err());
    assert!(matches!(
        queue.claim_recovery(2, "recovery-worker", &kinds).await,
        Err(JobError::StaleClaim)
    ));
    assert_eq!(
        queue
            .get_for("queue-fixture", &job.id)
            .await
            .unwrap()
            .unwrap()
            .attempt,
        1
    );
    db.admin.close().await;
    db.store.close().await;
}
#[tokio::test]
async fn fresh_rejections_release_capacity_but_keep_the_original_request_identity() {
    let db = isolated::create().await;
    let mut budget = limits();
    budget.max_pending = 1;
    let queue = JobQueue::new(db.store.clone(), budget).unwrap();
    let request = request("rejected");
    let queued = job(queue.submit(request.clone()).await.unwrap());
    assert!(
        queue
            .claim(1, "worker", &["unregistered_kind".into()])
            .await
            .unwrap()
            .is_none()
    );
    let claim = queue
        .claim(1, "worker", &["update_entity".into()])
        .await
        .unwrap()
        .unwrap();
    assert!(claim.operation_id().is_none());
    let rejected = queue.reject(&claim, "precondition_failed").await.unwrap();
    assert_eq!(rejected.state, JobState::Rejected);
    assert_eq!(rejected.error_code.as_deref(), Some("precondition_failed"));
    assert_eq!(job(queue.submit(request).await.unwrap()).id, queued.id);
    assert_eq!(
        job(queue.submit(self::request("next")).await.unwrap()).state,
        JobState::Queued
    );
    assert!(
        sqlx::query("DELETE FROM openmis_control.job WHERE id=$1")
            .bind(&queued.id)
            .execute(&db.admin)
            .await
            .is_err()
    );
    db.admin.close().await;
    db.store.close().await;
}
