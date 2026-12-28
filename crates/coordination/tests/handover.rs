#[path = "support/isolated.rs"]
mod isolated;
use openmis_coordination::{
    handover::{Family, HandoverError, HandoverRequest, HandoverState},
    installation::WriteMode,
    jobs::{JobError, JobLimits, JobQueue, Submission},
    operation::{
        AdmissionEvidence, OperationError, OperationLimits, OperationRequest, RequestIdentity,
    },
};
use serde_json::json;
use std::collections::BTreeMap;

fn request(key: &str) -> OperationRequest {
    OperationRequest {
        principal: "handover-fixture".into(),
        idempotency_key: format!("handover-request-{key}"),
        identity: RequestIdentity {
            operation_id: "update_entity".into(),
            target: "fixture-record".into(),
            payload: json!({"value": 1}),
            preconditions: BTreeMap::new(),
        },
    }
}
fn transfer() -> HandoverRequest {
    HandoverRequest {
        target_family: Family::Openbis,
        expected_epoch: 1,
        compatibility_report_id: "candidate-report".into(),
    }
}
fn limits() -> OperationLimits {
    OperationLimits {
        max_pending: 8,
        max_request_bytes: 4096,
        max_targets: 8,
    }
}

#[tokio::test]
async fn request_closes_new_admission_preserves_replays_and_drains_existing_jobs() {
    let db = isolated::create().await;
    assert!(!db.installation.is_empty());
    let queue = JobQueue::new(
        db.store.clone(),
        JobLimits {
            max_pending: 8,
            max_running: 2,
            max_request_bytes: 4096,
            lease_seconds: 30,
        },
    )
    .unwrap();
    let input = request("before-drain");
    let Submission::Job(job) = queue.submit(input.clone()).await.unwrap() else {
        panic!("expected a new job")
    };
    let (a, b) = tokio::join!(
        db.store.request_handover(transfer()),
        db.store.request_handover(transfer())
    );
    let handover = a.unwrap();
    assert_eq!(handover, b.unwrap());
    assert_eq!(handover.state, HandoverState::DrainingOpenmis);
    let installation = db.store.installation().await.unwrap().unwrap();
    assert_eq!(installation.mode, WriteMode::Enabled);
    assert!(!installation.admission_open);
    assert!(matches!(
        queue.submit(request("after-drain")).await,
        Err(JobError::StaleClaim)
    ));
    assert!(
        matches!(queue.submit(input).await.unwrap(), Submission::Job(replay) if replay.id == job.id)
    );
    assert!(
        queue
            .claim(1, "draining-worker", &["update_entity".into()])
            .await
            .unwrap()
            .is_some()
    );
    let rejected = db
        .store
        .admit_operation(request("new-direct-operation"), 1, limits(), || async {
            panic!("closed admission must reject before native validation")
        })
        .await;
    assert!(matches!(rejected, Err(OperationError::StaleOwner)));
    assert_eq!(
        db.store.handover(&handover.id).await.unwrap(),
        Some(handover.clone())
    );
    let blockers = db.store.handover_blockers(&handover.id).await.unwrap();
    assert!(
        blockers
            .iter()
            .any(|b| b.check == "durable-jobs" && b.count == 1)
    );
    let mut changed = transfer();
    changed.compatibility_report_id = "other-report".into();
    assert_eq!(
        db.store.request_handover(changed).await.unwrap_err(),
        HandoverError::Conflict
    );
    let blocked = db
        .store
        .abort_handover(
            &handover.id,
            handover.revision,
            "Operator interrupted transfer",
        )
        .await
        .unwrap();
    assert_eq!(blocked.state, HandoverState::Blocked);
    assert_eq!(
        db.store.installation().await.unwrap().unwrap().mode,
        WriteMode::Blocked
    );
    assert!(matches!(
        queue.submit(request("after-abort")).await,
        Err(JobError::StaleClaim)
    ));
    assert_eq!(
        db.store
            .abort_handover(&handover.id, handover.revision, "stale")
            .await
            .unwrap_err(),
        HandoverError::Conflict
    );
    db.admin.close().await;
    db.store.close().await;
}

#[tokio::test]
async fn direct_operation_receipts_survive_handover_without_revalidation() {
    let db = isolated::create().await;
    assert!(!db.installation.is_empty());
    let input = request("accepted-before-drain");
    let accepted = db
        .store
        .admit_operation(input.clone(), 1, limits(), || async {
            Ok(AdmissionEvidence {
                allocated_ids: vec![],
                targets: vec!["fixture-record".into()],
                participants: vec![],
            })
        })
        .await
        .unwrap();
    let h = db.store.request_handover(transfer()).await.unwrap();
    let replay = db
        .store
        .admit_operation(input, 1, limits(), || async {
            panic!("replay must not revalidate")
        })
        .await
        .unwrap();
    assert!(replay.replayed);
    assert_eq!(accepted.operation.id, replay.operation.id);
    assert!(
        db.store
            .handover_blockers(&h.id)
            .await
            .unwrap()
            .iter()
            .any(|b| b.check == "operations" && b.count == 1)
    );
    let mut wrong = transfer();
    wrong.expected_epoch = 2;
    assert_eq!(
        db.store.request_handover(wrong).await.unwrap_err(),
        HandoverError::StaleOwner
    );
    db.admin.close().await;
    db.store.close().await;
}

#[tokio::test]
async fn operator_notes_cannot_satisfy_fencing_or_reopen_admission() {
    use openmis_coordination::handover::EvidenceNote;
    let db = isolated::create().await;
    assert!(!db.installation.is_empty());
    let h = db.store.request_handover(transfer()).await.unwrap();
    let note = EvidenceNote {
        check: "database-fenced".into(),
        observed_value: "true".into(),
        evidence_ref: "fixture:unverified-assertion".into(),
        observed_at: "2026-12-28T00:00:00Z".into(),
    };
    let updated = db
        .store
        .note_handover_evidence(&h.id, h.revision, &[note])
        .await
        .unwrap();
    assert!(updated.verified_checks.as_object().unwrap().is_empty());
    assert_eq!(updated.state, HandoverState::DrainingOpenmis);
    assert!(
        !db.store
            .installation()
            .await
            .unwrap()
            .unwrap()
            .admission_open
    );
    assert!(
        db.store
            .abort_handover(&h.id, h.revision, "stale revision")
            .await
            .is_err()
    );
    db.admin.close().await;
    db.store.close().await;
}
