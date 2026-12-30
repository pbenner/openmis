use super::{isolated, request};
use openmis_coordination::jobs::{JobLimits, JobQueue};
use openmis_server::worker::{WorkerError, maintain_claim};
use std::time::Duration;

#[tokio::test]
async fn long_fixture_work_uses_the_production_lease_and_cannot_revive_expired_work() {
    let db = isolated::create().await;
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
    queue.submit(request(0)).await.unwrap();
    let claim = queue
        .claim(1, "retained-fixture", &["update_entity".into()])
        .await
        .unwrap()
        .unwrap();
    let result = maintain_claim(
        &queue,
        &claim,
        Duration::from_millis(100),
        Duration::from_secs(5),
        async {
            tokio::time::sleep(Duration::from_millis(1300)).await;
            // This terminal receipt requires the same live claim after its
            // original lease would have expired during slow file verification.
            queue.reject(&claim, "fixture_rejected").await
        },
    )
    .await
    .unwrap();
    result.unwrap();
    queue.submit(request(1)).await.unwrap();
    let expired = queue
        .claim(1, "expired-fixture", &["update_entity".into()])
        .await
        .unwrap()
        .unwrap();
    tokio::time::sleep(Duration::from_millis(1100)).await;
    let before = queue
        .get_for("worker-fixture", expired.id())
        .await
        .unwrap()
        .unwrap();
    let result = maintain_claim(
        &queue,
        &expired,
        Duration::from_millis(100),
        Duration::from_secs(5),
        std::future::pending::<()>(),
    )
    .await;
    assert_eq!(result, Err(WorkerError::StaleOwnership));
    let after = queue
        .get_for("worker-fixture", expired.id())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(after.revision, before.revision);
    assert_eq!(after.state, before.state);
    db.store.close().await;
    db.admin.close().await;
}
