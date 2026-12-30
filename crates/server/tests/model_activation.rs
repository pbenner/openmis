//! Actual native PostgreSQL participants with isolated control state and an
//! explicitly controlled source authority. Not a Java handover certification.
#[path = "model_activation/fixture.rs"]
mod fixture;
use fixture::*;
use openmis_coordination::coordinator::{CoordinatorEvent, CoordinatorObserver, CoordinatorPoint};
use openmis_coordination::{
    coordinator::{CoordinatorError, Execution},
    operation::{OperationState, Outcome},
};
use serde_json::json;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

struct InterruptAfterDecision(AtomicBool);
impl CoordinatorObserver for InterruptAfterDecision {
    fn reached(&self, event: &CoordinatorEvent<'_>) -> Result<(), CoordinatorError> {
        if event.point == CoordinatorPoint::DecisionCommitted
            && self.0.swap(false, Ordering::SeqCst)
        {
            Err(CoordinatorError::Interrupted)
        } else {
            Ok(())
        }
    }
}

#[tokio::test]
async fn native_activation_is_hidden_until_atomic_publication_and_retries_do_not_write_again() {
    let f = fixture().await;
    let coordinator = f.coordinator(None).await;
    let services = f.services();
    let preview = f
        .preview(json!({"kind":"catalog_release","schema_release_id":f.baseline.id()}))
        .await;
    assert!(preview.can_apply);
    let request = f.application(&preview).await;
    let mut denied = request.clone();
    denied.principal = f.observer.clone();
    assert!(services.execute(&coordinator, denied).await.is_err());
    let mut stale = request.clone();
    stale.identity.payload["bundle_revision"] = json!("changed-source");
    assert!(matches!(
        services.execute(&coordinator, stale).await,
        Err(CoordinatorError::Precondition)
    ));
    let mut forged = request.clone();
    forged.identity.payload["bundle"] = serde_json::to_value(&f.bundle).unwrap();
    assert!(matches!(
        services.execute(&coordinator, forged).await,
        Err(CoordinatorError::Invalid)
    ));
    let before = f.revision().await;
    let execution = services
        .execute(&coordinator, request.clone())
        .await
        .unwrap();
    let Execution::Resolved(proof) = execution else {
        panic!("Expected resolved metadata operation")
    };
    assert_eq!(proof.outcome(), Outcome::Commit);
    let id = proof.operation_id().to_owned();
    let after = f.revision().await;
    assert_ne!(before, after);
    assert!(f.store.model_application(&id).await.unwrap().is_none());
    assert!(
        f.store
            .model_scope(f.baseline.package_id(), f.baseline.generation())
            .await
            .unwrap()
            .revision
            .is_none()
    );
    let saved = f.store.model_preview(&preview.id.0).await.unwrap();
    assert!(
        f.inspector()
            .inspect(&f.actor, &saved.input.desired, &[])
            .await
            .is_err()
    );
    let receipt = f.publication.publish(proof).await.unwrap();
    assert_eq!(receipt.state, OperationState::Completed);
    assert_eq!(
        f.store.model_application(&id).await.unwrap().unwrap()["model_revision"],
        after
    );
    let scope = f
        .store
        .model_scope(f.baseline.package_id(), f.baseline.generation())
        .await
        .unwrap();
    assert_eq!(scope.definitions.len(), 8);
    let replay = services.execute(&coordinator, request).await.unwrap();
    let Execution::Replay(replay) = replay else {
        panic!("Expected immutable retry")
    };
    assert_eq!(replay.id, receipt.id);
    assert_eq!(replay.result_body, receipt.result_body);
    assert_eq!(f.revision().await, after);
    let preview = f
        .preview(json!({"kind":"catalog_release","schema_release_id":f.baseline.id()}))
        .await;
    let execution = services
        .execute(&coordinator, f.application(&preview).await)
        .await
        .unwrap();
    let Execution::Resolved(proof) = execution else {
        panic!("Expected no-op reapplication")
    };
    let again = f.publication.publish(proof).await.unwrap();
    assert!(again.allocated_ids.is_empty());
    assert_eq!(f.revision().await, after);
    assert_eq!(
        f.source.calls.load(std::sync::atomic::Ordering::SeqCst),
        0,
        "Supplied baseline reuse works offline"
    );
    drop(services);
    drop(coordinator);
    f.close().await;
}

#[tokio::test]
async fn rejected_source_rolls_back_and_decided_source_recovers_without_reverification_or_duplicate_metadata()
 {
    let f = fixture().await;
    let p = f.approved_proposal().await;
    let selector = json!({"kind":"approved_proposal","proposal_id":p.id,"candidate_revision":p.candidate.revision});
    let preview = f.preview(selector.clone()).await;
    let before = f.revision().await;
    let services = f.services();
    let coordinator = f.coordinator(None).await;
    // The source is accepted at validation, then unavailable after native SQL.
    f.source
        .reject_at
        .store(f.source.calls.load(Ordering::SeqCst) + 2, Ordering::SeqCst);
    let execution = services
        .execute(&coordinator, f.application(&preview).await)
        .await
        .unwrap();
    let Execution::Resolved(proof) = execution else {
        panic!("Source rejection should resolve an abort")
    };
    assert_eq!(proof.outcome(), Outcome::Abort);
    let failed_id = proof.operation_id().to_owned();
    let failed = f.publication.publish(proof).await.unwrap();
    assert_eq!(failed.state, OperationState::Failed);
    assert_eq!(f.revision().await, before);
    assert!(
        f.store
            .model_application(&failed_id)
            .await
            .unwrap()
            .is_none()
    );
    let release_id = format!("schema:{}", p.candidate.digest);
    assert!(
        f.store
            .catalog_release(&release_id)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        f.store
            .model_activation(&failed_id)
            .await
            .unwrap()
            .unwrap()
            .1
            .is_none()
    );
    f.source.reject_at.store(0, Ordering::SeqCst);
    let coordinator = f
        .coordinator(Some(Arc::new(InterruptAfterDecision(AtomicBool::new(
            true,
        )))))
        .await;
    let request = f.application(&preview).await;
    let execution = services
        .execute(&coordinator, request.clone())
        .await
        .unwrap();
    let Execution::Pending {
        operation_id,
        error: CoordinatorError::Interrupted,
    } = execution
    else {
        panic!("Expected interruption after the durable commit decision")
    };
    let record = f
        .store
        .operation_for(&f.actor, &operation_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(record.decision, Some(Outcome::Commit));
    assert!(
        f.store
            .model_application(&operation_id)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        f.store
            .catalog_release(&release_id)
            .await
            .unwrap()
            .is_none()
    );
    let calls = f.source.calls.load(Ordering::SeqCst);
    f.source.reject_at.store(calls + 1, Ordering::SeqCst);
    let resumed = coordinator
        .resume_decided(&operation_id, &services)
        .await
        .unwrap();
    let Execution::Resolved(proof) = resumed else {
        panic!("An immutable commit must recover while review is offline")
    };
    assert_eq!(proof.outcome(), Outcome::Commit);
    assert!(
        f.store
            .catalog_release(&release_id)
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(f.source.calls.load(Ordering::SeqCst), calls);
    // Force the final application insert to fail after catalog insertion. The
    // entire control publication must roll back while the native decision stays.
    sqlx::raw_sql("CREATE FUNCTION openmis_control.fixture_refuse_application() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'synthetic publication interruption'; END $$; CREATE TRIGGER fixture_refuse_application BEFORE INSERT ON openmis_control.model_application FOR EACH ROW EXECUTE FUNCTION openmis_control.fixture_refuse_application();").execute(&f.admin).await.unwrap();
    let committed_native = f.revision().await;
    assert!(f.publication.publish(proof).await.is_err());
    assert!(
        f.store
            .catalog_release(&release_id)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        f.store
            .model_application(&operation_id)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        f.store
            .model_scope(f.baseline.package_id(), f.baseline.generation())
            .await
            .unwrap()
            .revision
            .is_none()
    );
    sqlx::raw_sql("DROP TRIGGER fixture_refuse_application ON openmis_control.model_application; DROP FUNCTION openmis_control.fixture_refuse_application();").execute(&f.admin).await.unwrap();
    let resumed = coordinator
        .resume_decided(&operation_id, &services)
        .await
        .unwrap();
    let Execution::Resolved(proof) = resumed else {
        panic!("Publication retry must verify the same decided result")
    };
    let receipt = f.publication.publish(proof).await.unwrap();
    assert_eq!(receipt.state, OperationState::Completed);
    assert_eq!(f.revision().await, committed_native);
    assert_eq!(f.source.calls.load(Ordering::SeqCst), calls);
    let release = f.store.catalog_release(&release_id).await.unwrap().unwrap();
    assert_eq!(release.reviewed_origin().unwrap().candidate, p.candidate);
    assert_eq!(release.authority_ids(), p.lineage.authority_ids);
    assert_ne!(f.revision().await, before);
    let label: String =
        sqlx::query_scalar("SELECT label FROM property_types WHERE code='QUALITY_SCORE'")
            .fetch_one(&f.native)
            .await
            .unwrap();
    assert_eq!(label, "Reviewed quality score");
    assert_eq!(
        f.store
            .model_application(&operation_id)
            .await
            .unwrap()
            .unwrap()["source_revision"],
        p.candidate.revision
    );
    // A published reviewed catalog entry still needs fresh source evidence for
    // another activation. Read-only catalog/process use remains independent.
    let selector = dto_source(&release_id);
    assert!(
        openmis_server::services::model_source::resolve(&f.store, &f.verifier(), &selector)
            .await
            .is_err()
    );
    f.source.reject_at.store(0, Ordering::SeqCst);
    let resolved =
        openmis_server::services::model_source::resolve(&f.store, &f.verifier(), &selector)
            .await
            .unwrap();
    assert_eq!(resolved.bundle_revision(), release_id);
    assert!(!resolved.review_evidence().is_empty());
    assert!(resolved.fresh_until().is_some());
    let preview = f
        .preview(json!({"kind":"catalog_release","schema_release_id":release_id}))
        .await;
    let execution = services
        .execute(&coordinator, f.application(&preview).await)
        .await
        .unwrap();
    let Execution::Resolved(proof) = execution else {
        panic!("Reviewed catalog reapplication should resolve")
    };
    let replayed = f.publication.publish(proof).await.unwrap();
    assert!(replayed.allocated_ids.is_empty());
    assert_eq!(
        f.store.catalog_release(&release_id).await.unwrap().unwrap(),
        release
    );
    drop(services);
    drop(coordinator);
    f.close().await;
}
fn dto_source(id: &str) -> openmis_contracts::dto::ApprovedSchemaSource {
    serde_json::from_value(json!({"kind":"catalog_release","schema_release_id":id})).unwrap()
}

#[derive(Default)]
struct BeforeDecision {
    reached: AtomicBool,
    released: std::sync::Mutex<bool>,
    wake: std::sync::Condvar,
}
impl BeforeDecision {
    fn release(&self) {
        *self.released.lock().unwrap() = true;
        self.wake.notify_all();
    }
}
impl CoordinatorObserver for BeforeDecision {
    fn reached(&self, event: &CoordinatorEvent<'_>) -> Result<(), CoordinatorError> {
        if event.point != CoordinatorPoint::BeforeDecision {
            return Ok(());
        }
        tokio::task::block_in_place(|| {
            self.reached.store(true, Ordering::SeqCst);
            let (released, _) = self
                .wake
                .wait_timeout_while(
                    self.released.lock().unwrap(),
                    std::time::Duration::from_secs(10),
                    |released| !*released,
                )
                .unwrap();
            if *released {
                Ok(())
            } else {
                Err(CoordinatorError::Interrupted)
            }
        })
    }
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn editing_the_proposal_after_prepare_forces_a_durable_abort_before_commit() {
    let f = fixture().await;
    let p = f.approved_proposal().await;
    let preview=f.preview(json!({"kind":"approved_proposal","proposal_id":p.id,"candidate_revision":p.candidate.revision})).await;
    let before = f.revision().await;
    let services = f.services();
    let gate = Arc::new(BeforeDecision::default());
    let coordinator = f.coordinator(Some(gate.clone())).await;
    let request = f.application(&preview).await;
    let worker_services = services.clone();
    let worker_coordinator = coordinator.clone();
    let work =
        tokio::spawn(async move { worker_services.execute(&worker_coordinator, request).await });
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while !gate.reached.load(Ordering::SeqCst) {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
    let mut draft = p.draft.clone();
    draft.candidate_bundle.definitions.property_definitions[0]
        .description
        .default
        .push_str(" changed after preparation");
    let request = f
        .request(
            "update_schema_proposal",
            &p.id,
            Some(&p.revision),
            serde_json::to_value(draft).unwrap(),
        )
        .await;
    let edited = f
        .proposals()
        .submit(request, chrono::Utc::now().timestamp())
        .await;
    gate.release();
    edited.unwrap();
    let execution = work.await.unwrap().unwrap();
    let Execution::Resolved(proof) = execution else {
        panic!("Changed approval must settle a durable abort")
    };
    assert_eq!(proof.outcome(), Outcome::Abort);
    let receipt = f.publication.publish(proof).await.unwrap();
    assert_eq!(
        receipt.error_code.as_deref(),
        Some("model_activation_invalidated")
    );
    assert_eq!(f.revision().await, before);
    assert!(
        f.store
            .catalog_release(&format!("schema:{}", p.candidate.digest))
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        f.store
            .model_application(&receipt.id)
            .await
            .unwrap()
            .is_none()
    );
    let prepared: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_prepared_xacts WHERE database=current_database()",
    )
    .fetch_one(&f.native)
    .await
    .unwrap();
    assert_eq!(prepared, 0);
    drop(services);
    drop(coordinator);
    f.close().await;
}
struct PreparationDelay;
impl CoordinatorObserver for PreparationDelay {
    fn reached(&self, event: &CoordinatorEvent<'_>) -> Result<(), CoordinatorError> {
        if event.point == CoordinatorPoint::BeforeDecision {
            std::thread::sleep(std::time::Duration::from_secs(4));
        }
        Ok(())
    }
}
#[tokio::test]
async fn source_evidence_that_expires_during_preparation_cannot_authorize_commit() {
    let mut f = fixture().await;
    f.authority.freshness_seconds = 3;
    let p = f.approved_proposal().await;
    let preview=f.preview(json!({"kind":"approved_proposal","proposal_id":p.id,"candidate_revision":p.candidate.revision})).await;
    let before = f.revision().await;
    let services = f.services();
    let coordinator = f.coordinator(Some(Arc::new(PreparationDelay))).await;
    let execution = services
        .execute(&coordinator, f.application(&preview).await)
        .await
        .unwrap();
    let Execution::Resolved(proof) = execution else {
        panic!("Expired source evidence must resolve an abort")
    };
    assert_eq!(proof.outcome(), Outcome::Abort);
    let receipt = f.publication.publish(proof).await.unwrap();
    assert_eq!(
        receipt.error_code.as_deref(),
        Some("model_activation_invalidated")
    );
    assert_eq!(f.revision().await, before);
    assert!(
        f.store
            .model_application(&receipt.id)
            .await
            .unwrap()
            .is_none()
    );
    drop(services);
    drop(coordinator);
    f.close().await;
}
