#[path = "../../coordination/tests/support/isolated.rs"]
mod isolated;
#[path = "worker/lease.rs"]
mod lease;
use openmis_coordination::{
    jobs::{JobClaim, JobLimits, JobQueue, JobState, Submission},
    operation::{OperationRequest, RequestIdentity},
};
use openmis_server::worker::{
    DispatchOutcome, JobDispatcher, Worker, WorkerError, WorkerLimits, WorkerMode,
};
use serde_json::json;
use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::sync::{Semaphore, mpsc, oneshot};
struct Dispatcher {
    kinds: Vec<String>,
    started: mpsc::Sender<String>,
    gate: Arc<Semaphore>,
    active: Arc<AtomicUsize>,
    peak: Arc<AtomicUsize>,
}
struct Active(Arc<AtomicUsize>);
impl Drop for Active {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}
impl JobDispatcher for Dispatcher {
    fn kinds(&self) -> &[String] {
        &self.kinds
    }
    async fn dispatch(
        &self,
        _queue: JobQueue,
        claim: Arc<JobClaim>,
    ) -> Result<DispatchOutcome, WorkerError> {
        let current = self.active.fetch_add(1, Ordering::SeqCst) + 1;
        let _active = Active(self.active.clone());
        self.peak.fetch_max(current, Ordering::SeqCst);
        self.started.send(claim.id().into()).await.unwrap();
        let permit = self.gate.acquire().await.unwrap();
        permit.forget();
        Ok(DispatchOutcome::Rejected("fixture_rejected".into()))
    }
}
fn limits() -> WorkerLimits {
    WorkerLimits {
        max_concurrent: 2,
        poll_interval: Duration::from_millis(20),
        heartbeat_interval: Duration::from_millis(100),
        job_deadline: Duration::from_secs(10),
        shutdown_grace: Duration::from_millis(300),
    }
}
fn request(index: usize) -> OperationRequest {
    OperationRequest {
        principal: "worker-fixture".into(),
        idempotency_key: format!("worker-request-{index:04}"),
        identity: RequestIdentity {
            operation_id: "update_entity".into(),
            target: index.to_string(),
            payload: json!({"value":1}),
            preconditions: BTreeMap::new(),
        },
    }
}
#[tokio::test]
async fn worker_bounds_dispatch_and_renews_durable_claims_without_local_queue_authority() {
    let db = isolated::create().await;
    assert!(!db.installation.is_empty());
    let queue = JobQueue::new(
        db.store.clone(),
        JobLimits {
            max_pending: 8,
            max_running: 2,
            max_request_bytes: 4096,
            lease_seconds: 1,
        },
    )
    .unwrap();
    let mut ids = Vec::new();
    for i in 0..4 {
        let Submission::Job(job) = queue.submit(request(i)).await.unwrap() else {
            panic!("fresh job")
        };
        ids.push(job.id);
    }
    let (started, mut rx) = mpsc::channel(8);
    let gate = Arc::new(Semaphore::new(0));
    let active = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    let dispatcher = Arc::new(Dispatcher {
        kinds: vec!["update_entity".into()],
        started,
        gate: gate.clone(),
        active: active.clone(),
        peak: peak.clone(),
    });
    let worker = Worker::new(
        queue.clone(),
        "bounded-worker".into(),
        WorkerMode::Dispatch(1),
        limits(),
        dispatcher,
    )
    .unwrap();
    let (stop, shutdown) = oneshot::channel();
    let running = tokio::spawn(worker.run(async {
        let _ = shutdown.await;
    }));
    for _ in 0..2 {
        tokio::time::timeout(Duration::from_secs(3), rx.recv())
            .await
            .unwrap()
            .unwrap();
    }
    tokio::time::sleep(Duration::from_millis(1200)).await;
    let mut claimed = 0;
    let mut queued = 0;
    for id in &ids {
        let job = queue.get_for("worker-fixture", id).await.unwrap().unwrap();
        if job.state == JobState::Running {
            claimed += 1;
            assert!(job.revision > 3);
        } else if job.state == JobState::Queued {
            queued += 1;
        }
    }
    assert_eq!((claimed, queued), (2, 2));
    assert_eq!(peak.load(Ordering::SeqCst), 2);
    gate.add_permits(4);
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let mut done = true;
            for id in &ids {
                done &= queue
                    .get_for("worker-fixture", id)
                    .await
                    .unwrap()
                    .unwrap()
                    .state
                    == JobState::Rejected;
            }
            if done {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    stop.send(()).unwrap();
    running.await.unwrap().unwrap();
    assert_eq!(active.load(Ordering::SeqCst), 0);
    db.admin.close().await;
    db.store.close().await;
}
#[tokio::test]
async fn heartbeat_loss_cancels_dispatch_without_releasing_the_claim_for_reexecution() {
    let db = isolated::create().await;
    let queue = JobQueue::new(
        db.store.clone(),
        JobLimits {
            max_pending: 8,
            max_running: 1,
            max_request_bytes: 4096,
            lease_seconds: 30,
        },
    )
    .unwrap();
    let Submission::Job(job) = queue.submit(request(0)).await.unwrap() else {
        panic!("fresh job")
    };
    let (started, mut rx) = mpsc::channel(2);
    let active = Arc::new(AtomicUsize::new(0));
    let dispatcher = Arc::new(Dispatcher {
        kinds: vec!["update_entity".into()],
        started,
        gate: Arc::new(Semaphore::new(0)),
        active: active.clone(),
        peak: Arc::new(AtomicUsize::new(0)),
    });
    let worker = Worker::new(
        queue.clone(),
        "expired-worker".into(),
        WorkerMode::Dispatch(1),
        limits(),
        dispatcher,
    )
    .unwrap();
    let (stop, shutdown) = oneshot::channel();
    let running = tokio::spawn(worker.run(async {
        let _ = shutdown.await;
    }));
    tokio::time::timeout(Duration::from_secs(3), rx.recv())
        .await
        .unwrap()
        .unwrap();
    sqlx::query("UPDATE openmis_control.job SET lease_until=clock_timestamp()-interval '1 second' WHERE id=$1").bind(&job.id).execute(&db.admin).await.unwrap();
    tokio::time::timeout(Duration::from_secs(3), async {
        while active.load(Ordering::SeqCst) != 0 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    assert!(
        queue
            .claim(1, "another-worker", &["update_entity".into()])
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(
        queue
            .get_for("worker-fixture", &job.id)
            .await
            .unwrap()
            .unwrap()
            .attempt,
        1
    );
    stop.send(()).unwrap();
    running.await.unwrap().unwrap();
    db.admin.close().await;
    db.store.close().await;
}

#[tokio::test]
async fn execution_and_shutdown_deadlines_leave_incomplete_claims_for_fenced_recovery() {
    for stop_early in [false, true] {
        let db = isolated::create().await;
        let queue = JobQueue::new(
            db.store.clone(),
            JobLimits {
                max_pending: 4,
                max_running: 1,
                max_request_bytes: 4096,
                lease_seconds: 30,
            },
        )
        .unwrap();
        let Submission::Job(job) = queue.submit(request(0)).await.unwrap() else {
            panic!("fresh job")
        };
        let (started, mut rx) = mpsc::channel(2);
        let active = Arc::new(AtomicUsize::new(0));
        let dispatcher = Arc::new(Dispatcher {
            kinds: vec!["update_entity".into()],
            started,
            gate: Arc::new(Semaphore::new(0)),
            active: active.clone(),
            peak: Arc::new(AtomicUsize::new(0)),
        });
        let mut budget = limits();
        budget.max_concurrent = 1;
        budget.shutdown_grace = Duration::from_millis(50);
        if !stop_early {
            budget.job_deadline = Duration::from_millis(150);
        }
        let worker = Worker::new(
            queue.clone(),
            "deadline-worker".into(),
            WorkerMode::Dispatch(1),
            budget,
            dispatcher,
        )
        .unwrap();
        let (stop, shutdown) = oneshot::channel();
        let running = tokio::spawn(worker.run(async {
            let _ = shutdown.await;
        }));
        tokio::time::timeout(Duration::from_secs(3), rx.recv())
            .await
            .unwrap()
            .unwrap();
        if !stop_early {
            tokio::time::timeout(Duration::from_secs(3), async {
                while active.load(Ordering::SeqCst) != 0 {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            })
            .await
            .unwrap();
        }
        stop.send(()).unwrap();
        let result = running.await.unwrap();
        if stop_early {
            assert_eq!(result, Err(WorkerError::DrainDeadline));
        } else {
            result.unwrap();
        }
        assert!(
            queue
                .claim(1, "replacement-worker", &["update_entity".into()])
                .await
                .unwrap()
                .is_none()
        );
        assert_eq!(
            queue
                .get_for("worker-fixture", &job.id)
                .await
                .unwrap()
                .unwrap()
                .state,
            JobState::Running
        );
        assert!(queue.reclaim_fenced(1).await.is_err());
        db.admin.close().await;
        db.store.close().await;
    }
}
