use super::*;
use openmis_coordination::jobs::{JobLimits, JobQueue, Submission};
use openmis_server::{
    services::transfer_publication::TransferDispatcher,
    worker::{DispatchOutcome, JobDispatcher, WorkerError},
};
use std::sync::atomic::{AtomicI64, Ordering};

#[tokio::test]
async fn durable_dispatch_recovers_and_replays_before_expired_staging_is_touched() {
    let env = setup::Environment::new().await;
    let target =
        json!({"kind":"entity_files","owner":{"kind":"objects","id":env.owner},"parent_id":null});
    let (transfer, request, _upload) = env
        .upload("dispatch", target, &[("recovered", b"durable job bytes")])
        .await;
    let queue = JobQueue::new(
        env.f.store.clone(),
        JobLimits {
            max_pending: 16,
            max_running: 2,
            max_request_bytes: 65536,
            lease_seconds: 60,
        },
    )
    .unwrap();
    let Submission::Job(_) = queue.submit(request.clone()).await.unwrap() else {
        panic!("new job")
    };
    let clock = Arc::new(AtomicI64::new(1001));
    let observed = clock.clone();
    let (access, read_pool) = admission::access(&env, None).await;
    let (api, chunks) = env
        .components_with(access, Arc::new(move || observed.load(Ordering::SeqCst)))
        .await;
    let dispatcher = TransferDispatcher::new(
        env.f.store.clone(),
        env.coordinator.clone(),
        env.f.publication.clone(),
        chunks,
        vec![],
        vec![env.worker.clone()],
    )
    .unwrap();
    let claim = Arc::new(
        queue
            .claim(1, "afs-transfer-worker", dispatcher.kinds())
            .await
            .unwrap()
            .unwrap(),
    );
    env.stop.store(true, Ordering::SeqCst);
    assert!(matches!(
        dispatcher
            .dispatch(queue.clone(), claim.clone())
            .await
            .unwrap(),
        DispatchOutcome::Recovering
    ));
    assert!(
        env.f
            .store
            .transfer_published_resources(&env.f.actor, &transfer.id)
            .await
            .unwrap()
            .is_none()
    );
    // Status remains available while its own native publication is pending.
    assert_eq!(
        api.get(&env.f.actor, &transfer.id, 1002)
            .await
            .unwrap()
            .state,
        openmis_domain::transfer::State::Publishing
    );
    let cancel = openmis_coordination::operation::OperationRequest {
        principal: env.f.actor.clone(),
        idempotency_key: "too-late-native-cancel".into(),
        identity: openmis_coordination::operation::RequestIdentity {
            operation_id: "cancel_transfer".into(),
            target: format!("transfer:{}", transfer.id),
            payload: json!({}),
            preconditions: std::collections::BTreeMap::from([(
                "if-match".into(),
                format!("\"{}\"", transfer.manifest_revision),
            )]),
        },
    };
    assert!(matches!(
        api.cancel(cancel, 1002).await,
        Err(openmis_coordination::transfers::StopError::TooLate)
    ));
    clock.store(1_000_000, Ordering::SeqCst);
    assert!(matches!(
        dispatcher
            .dispatch(queue.clone(), claim.clone())
            .await
            .unwrap(),
        DispatchOutcome::Completed
    ));
    let resources = env
        .f
        .store
        .transfer_published_resources(&env.f.actor, &transfer.id)
        .await
        .unwrap()
        .unwrap();
    let operation = env
        .f
        .store
        .lookup_operation_request(&request)
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(
        dispatcher
            .dispatch(queue.clone(), claim.clone())
            .await
            .unwrap(),
        DispatchOutcome::Completed
    ));
    assert_eq!(
        env.f
            .store
            .lookup_operation_request(&request)
            .await
            .unwrap()
            .unwrap()
            .id,
        operation.id
    );
    assert_eq!(
        env.f
            .store
            .transfer_published_resources(&env.f.actor, &transfer.id)
            .await
            .unwrap()
            .unwrap(),
        resources
    );
    queue.finish(&claim).await.unwrap();
    // A completed or superseded lease cannot perform additional worker I/O.
    assert!(matches!(
        dispatcher.dispatch(queue, claim).await,
        Err(WorkerError::StaleOwnership)
    ));
    drop(dispatcher);
    drop(api);
    read_pool.close().await;
    env.close().await;
}
