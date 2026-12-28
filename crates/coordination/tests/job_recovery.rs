#[path = "support/generation.rs"]
#[allow(
    dead_code,
    reason = "Other integration binaries exercise deliberate native incident helpers."
)]
mod generation;
#[path = "support/mutation.rs"]
mod mutation;
#[path = "support/process_fixture.rs"]
mod process_fixture;
use openmis_coordination::{
    coordinator::{
        Coordinator, CoordinatorError, CoordinatorEvent, CoordinatorLimits, CoordinatorObserver,
        CoordinatorPoint, Execution,
    },
    jobs::{JobError, JobLimits, JobQueue, JobState, Submission},
    operation::{OperationLimits, OperationRequest, OperationState, RequestIdentity},
    participant::PgInventory,
    publication::{Publication, ReadLimits},
    recovery::Recovery,
    storage_participant::{StorageChange, StorageInventory},
};
use serde_json::json;
use std::{
    collections::BTreeMap,
    io::Cursor,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
struct Interrupt;
impl CoordinatorObserver for Interrupt {
    fn reached(&self, event: &CoordinatorEvent<'_>) -> Result<(), CoordinatorError> {
        if event.point == CoordinatorPoint::DecisionCommitted {
            Err(CoordinatorError::Interrupted)
        } else {
            Ok(())
        }
    }
}
#[tokio::test]
async fn expired_job_resumes_its_commit_only_after_fencing_and_cannot_reuse_an_old_fence() {
    let g = generation::Generation::create().await;
    let queue = JobQueue::new(
        g.store.clone(),
        JobLimits {
            max_pending: 8,
            max_running: 2,
            max_request_bytes: 4096,
            lease_seconds: 30,
        },
    )
    .unwrap();
    let request = OperationRequest {
        principal: g.old.clone(),
        idempotency_key: format!("job-{}", g.old),
        identity: RequestIdentity {
            operation_id: "update_entity".into(),
            target: g.old.clone(),
            payload: json!({"value":1}),
            preconditions: BTreeMap::new(),
        },
    };
    let Submission::Job(job) = queue.submit(request.clone()).await.unwrap() else {
        panic!("fresh job required")
    };
    assert!(job.operation_id.is_none());
    let kinds = vec!["update_entity".into()];
    let claim = queue.claim(1, "old-worker", &kinds).await.unwrap().unwrap();
    let storage = StorageInventory::open(g.store.clone(), vec![g.storage(1)], None)
        .await
        .unwrap();
    let driver = storage.get("storage-main").unwrap();
    let change = StorageChange::Put {
        path: "existing".into(),
        expected: driver.inspect("existing").await.unwrap(),
        content: driver.stage(Cursor::new(b"new".to_vec())).await.unwrap(),
    };
    let pg = PgInventory::connect(vec![g.native("A"), g.native("B")])
        .await
        .unwrap();
    let coordinator = Coordinator::open(
        g.store.clone(),
        1,
        pg,
        storage,
        CoordinatorLimits {
            operations: OperationLimits {
                max_pending: 64,
                max_request_bytes: 4096,
                max_targets: 8,
            },
            max_active: 2,
            max_result_bytes: 4096,
        },
        Some(Arc::new(Interrupt)),
    )
    .await
    .unwrap();
    let calls = Arc::new(AtomicUsize::new(0));
    let Execution::Pending { operation_id, .. } = coordinator
        .execute_job(
            &claim,
            mutation::Work {
                id: g.old.clone(),
                storage: Some(change),
                calls: calls.clone(),
            },
            &mutation::Verifier(&g),
        )
        .await
        .unwrap()
    else {
        panic!("controlled interruption required")
    };
    assert_eq!(
        queue
            .get_for(&g.old, &job.id)
            .await
            .unwrap()
            .unwrap()
            .operation_id
            .as_deref(),
        Some(operation_id.as_str())
    );
    let mut admin = g.control_connection().await;
    sqlx::query("UPDATE openmis_control.job SET lease_until=clock_timestamp()-interval '1 second' WHERE id=$1").bind(&job.id).execute(&mut admin).await.unwrap();
    assert!(matches!(
        queue.heartbeat(&claim, None).await,
        Err(JobError::StaleClaim)
    ));
    assert!(matches!(
        coordinator
            .resume_decided(&operation_id, &mutation::Verifier(&g))
            .await,
        Err(CoordinatorError::StaleOwner)
    ));
    assert!(
        queue
            .claim(1, "would-be-successor", &kinds)
            .await
            .unwrap()
            .is_none()
    );
    assert!(queue.reclaim_fenced(1).await.is_err());
    let mut unaccepted = request.clone();
    unaccepted.idempotency_key.push_str("-unaccepted");
    let Submission::Job(unaccepted) = queue.submit(unaccepted).await.unwrap() else {
        panic!("fresh request required")
    };
    let _unaccepted_claim = queue
        .claim(1, "admission-worker", &kinds)
        .await
        .unwrap()
        .unwrap();
    let mut waiting = request.clone();
    waiting.idempotency_key.push_str("-waiting");
    let Submission::Job(waiting) = queue.submit(waiting).await.unwrap() else {
        panic!("queued request required")
    };
    assert!(matches!(
        queue.claim(1, "capacity-worker", &kinds).await,
        Err(JobError::Capacity)
    ));
    drop(coordinator);
    g.fence().await;
    assert!(!g.fixture.engine(&["start", &g.fixture.id]).status.success());
    assert_eq!(queue.reclaim_fenced(2).await.unwrap(), 3);
    assert_eq!(queue.reclaim_fenced(2).await.unwrap(), 0);
    for pending in [&unaccepted, &waiting] {
        let current = queue.get_for(&g.old, &pending.id).await.unwrap().unwrap();
        assert_eq!(current.state, JobState::Queued);
        assert_eq!(current.epoch, 2);
        assert!(current.operation_id.is_none());
    }
    assert!(matches!(
        queue.claim(2, "premature-admission-worker", &kinds).await,
        Err(JobError::StaleClaim)
    ));
    let new_claim = queue
        .claim_recovery(2, "recovery-worker", &kinds)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(new_claim.attempt(), 2);
    assert!(new_claim.request().is_err());
    assert_eq!(new_claim.operation_id(), Some(operation_id.as_str()));
    let storage = StorageInventory::open(g.store.clone(), vec![g.storage(2)], None)
        .await
        .unwrap();
    let recovery = Recovery::open(
        g.store.clone(),
        2,
        vec![g.recovery("A"), g.recovery("B")],
        storage,
        2,
        None,
    )
    .await
    .unwrap();
    let Execution::Resolved(proof) = recovery
        .recover(&operation_id, &mutation::Verifier(&g))
        .await
        .unwrap()
    else {
        panic!("fenced job must resolve")
    };
    let publication = Publication::new(
        g.store.clone(),
        ReadLimits {
            max_resources: 16,
            max_response_bytes: 4096,
            max_active_reads: 2,
            max_wait: Duration::ZERO,
            poll_interval: Duration::from_millis(10),
            deadline: Duration::from_secs(2),
        },
    )
    .unwrap();
    assert_eq!(
        publication.publish(proof).await.unwrap().state,
        OperationState::Completed
    );
    assert_eq!(
        queue.finish(&new_claim).await.unwrap().state,
        JobState::Completed
    );
    assert!(queue.finish(&claim).await.is_err());
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert!(
        matches!(queue.submit(request).await.unwrap(),Submission::ExistingOperation(record) if record.state==OperationState::Completed)
    );
    let ownership = g.store.recovery_ownership(2).await.unwrap();
    let second = g
        .store
        .begin_fence(2, ownership.inventory().clone())
        .await
        .unwrap();
    assert!(
        g.store.recovery_ownership(2).await.is_err(),
        "An earlier completed fence cannot authorize work during a new fence attempt"
    );
    assert!(
        queue
            .claim_recovery(2, "old-recovery-worker", &kinds)
            .await
            .is_err()
    );
    second.release().await.unwrap();
    g.close().await;
}
