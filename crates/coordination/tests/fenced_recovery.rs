#[path = "support/mutation.rs"]
mod mutation;
use mutation::{Verifier, Work};
#[path = "support/generation.rs"]
mod generation;
#[path = "support/process_fixture.rs"]
mod process_fixture;
use generation::Generation;
use openmis_coordination::{
    coordinator::{
        Coordinator, CoordinatorError, CoordinatorEvent, CoordinatorLimits, CoordinatorObserver,
        CoordinatorPoint, Execution,
    },
    operation::{OperationLimits, OperationRequest, OperationState, Outcome, RequestIdentity},
    participant::{ParticipantState, PgInventory},
    publication::{Publication, ReadLimits},
    recovery::Recovery,
    storage_participant::{StorageChange, StorageInventory},
};
use serde_json::json;
use std::{
    collections::BTreeMap,
    fs,
    io::Cursor,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

struct Interrupt {
    point: CoordinatorPoint,
    resource: Option<&'static str>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Damage {
    None,
    ContradictoryCommit,
    UndeclaredPrepared,
}
impl CoordinatorObserver for Interrupt {
    fn reached(&self, event: &CoordinatorEvent<'_>) -> Result<(), CoordinatorError> {
        if event.point == self.point && event.resource == self.resource {
            Err(CoordinatorError::Interrupted)
        } else {
            Ok(())
        }
    }
}
#[tokio::test]
async fn fenced_restart_observes_every_participant_and_never_resubmits_business_work() {
    for (point, resource, committed, expected_calls, damage) in [
        (
            CoordinatorPoint::IntentDurable,
            None,
            false,
            0,
            Damage::None,
        ),
        (
            CoordinatorPoint::ParticipantPrepared,
            Some("postgres-A"),
            false,
            1,
            Damage::None,
        ),
        (
            CoordinatorPoint::BeforeDecision,
            None,
            false,
            1,
            Damage::None,
        ),
        (
            CoordinatorPoint::DecisionCommitted,
            None,
            true,
            1,
            Damage::None,
        ),
        (
            CoordinatorPoint::ParticipantResolved,
            Some("postgres-A"),
            true,
            1,
            Damage::None,
        ),
        (
            CoordinatorPoint::ParticipantResolved,
            Some("postgres-B"),
            true,
            1,
            Damage::None,
        ),
        (
            CoordinatorPoint::ParticipantResolved,
            Some("storage-main"),
            true,
            1,
            Damage::None,
        ),
        (
            CoordinatorPoint::DecisionCommitted,
            None,
            true,
            1,
            Damage::ContradictoryCommit,
        ),
        (
            CoordinatorPoint::BeforeDecision,
            None,
            false,
            1,
            Damage::UndeclaredPrepared,
        ),
    ] {
        let generation = Generation::create().await;
        let store = &generation.store;
        let storage = StorageInventory::open(store.clone(), vec![generation.storage(1)], None)
            .await
            .unwrap();
        let driver = storage.get("storage-main").unwrap();
        let content = driver.stage(Cursor::new(b"new".to_vec())).await.unwrap();
        let before = driver.inspect("existing").await.unwrap();
        let pg = PgInventory::connect(vec![generation.native("A"), generation.native("B")])
            .await
            .unwrap();
        let coordinator = Coordinator::open(
            store.clone(),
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
            Some(Arc::new(Interrupt { point, resource })),
        )
        .await
        .unwrap();
        let calls = Arc::new(AtomicUsize::new(0));
        let request = OperationRequest {
            principal: generation.old.clone(),
            idempotency_key: format!("request-{}", generation.old),
            identity: RequestIdentity {
                operation_id: "update_entity".into(),
                target: generation.old.clone(),
                payload: json!({"value":1}),
                preconditions: BTreeMap::new(),
            },
        };
        let result = coordinator
            .execute(
                request,
                Work {
                    id: generation.old.clone(),
                    storage: Some(StorageChange::Put {
                        path: "existing".into(),
                        expected: before,
                        content,
                    }),
                    calls: calls.clone(),
                },
                &Verifier(&generation),
            )
            .await
            .unwrap();
        let Execution::Pending {
            operation_id,
            error,
        } = result
        else {
            panic!("Injected interruption must stay pending")
        };
        assert_eq!(error, CoordinatorError::Interrupted);
        drop(coordinator);
        assert_eq!(calls.load(Ordering::SeqCst), expected_calls);
        let op = store
            .operation_for(&generation.old, &operation_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(op.state, OperationState::Recovering);
        assert_eq!(
            store.decision(&operation_id).await.unwrap().is_some(),
            committed
        );
        assert!(store.recovery_ownership(1).await.is_err());
        if damage == Damage::ContradictoryCommit {
            let tickets = store.participants(&operation_id, 1).await.unwrap();
            generation
                .contradict_commit_for_test(
                    tickets
                        .iter()
                        .find(|t| t.resource() == "postgres-A")
                        .unwrap()
                        .transaction_id(),
                )
                .await;
        }
        if damage == Damage::UndeclaredPrepared {
            generation.undeclared_prepared_for_test().await;
        }
        generation.fence().await;
        assert!(
            !generation
                .fixture
                .engine(&["start", &generation.fixture.id])
                .status
                .success()
        );
        if point == CoordinatorPoint::IntentDurable {
            let storage = StorageInventory::open(store.clone(), vec![generation.storage(2)], None)
                .await
                .unwrap();
            assert!(matches!(
                Recovery::open(
                    store.clone(),
                    2,
                    vec![generation.recovery("A")],
                    storage,
                    2,
                    None
                )
                .await,
                Err(CoordinatorError::Invalid)
            ));
        }
        let storage = StorageInventory::open(store.clone(), vec![generation.storage(2)], None)
            .await
            .unwrap();
        let recovery = Recovery::open(
            store.clone(),
            2,
            vec![generation.recovery("A"), generation.recovery("B")],
            storage,
            2,
            None,
        )
        .await;
        if damage == Damage::UndeclaredPrepared {
            assert!(matches!(recovery, Err(CoordinatorError::UnknownOutcome)));
            assert!(store.decision(&operation_id).await.unwrap().is_none());
            assert_eq!(generation.prepared().await.len(), 3);
            // All prepared work remains untouched for operator investigation.
            generation.close().await;
            continue;
        }
        let recovery = recovery.unwrap();
        assert_eq!(
            recovery.pending(None, 16).await.unwrap(),
            vec![operation_id.clone()]
        );
        let result = recovery
            .recover(&operation_id, &Verifier(&generation))
            .await
            .unwrap();
        if damage == Damage::ContradictoryCommit {
            assert!(matches!(
                result,
                Execution::Pending {
                    error: CoordinatorError::UnknownOutcome,
                    ..
                }
            ));
            let op = store
                .operation_for(&generation.old, &operation_id)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(op.state, OperationState::Recovering);
            assert!(op.result_body.is_none());
            assert_eq!(
                store
                    .decision(&operation_id)
                    .await
                    .unwrap()
                    .unwrap()
                    .outcome,
                Outcome::Commit
            );
            assert_eq!(generation.prepared().await.len(), 1);
            assert_eq!(generation.read("A").await, 0);
            assert_eq!(generation.read("B").await, 0);
            assert_eq!(
                fs::read(generation.roots.native.join("existing")).unwrap(),
                b"original"
            );
            assert_eq!(calls.load(Ordering::SeqCst), 1);
            // Retain this deliberate integrity incident and the still-prepared B
            // transaction. The test must not hide it with an automatic rollback.
            generation.close().await;
            continue;
        }
        let Execution::Resolved(proof) = result else {
            panic!("Recoverable fixture must resolve")
        };
        let outcome = if committed {
            Outcome::Commit
        } else {
            Outcome::Abort
        };
        assert_eq!(proof.outcome(), outcome);
        assert_eq!(proof.epoch(), 2);
        let result = recovery
            .recover(&operation_id, &Verifier(&generation))
            .await
            .unwrap();
        assert!(matches!(result, Execution::Resolved(_)));
        assert_eq!(calls.load(Ordering::SeqCst), expected_calls);
        assert_eq!(
            store
                .decision(&operation_id)
                .await
                .unwrap()
                .unwrap()
                .outcome,
            outcome
        );
        let participants = store.participants(&operation_id, 2).await.unwrap();
        assert_eq!(participants.len(), 3);
        assert!(participants.iter().all(|p| p.state()
            == if committed {
                ParticipantState::Committed
            } else {
                ParticipantState::Aborted
            }));
        let op = store
            .operation_for(&generation.old, &operation_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            op.state,
            if committed {
                OperationState::Committing
            } else {
                OperationState::Aborting
            }
        );
        assert!(op.result_body.is_none());
        assert_eq!(
            store.installation().await.unwrap().unwrap().mode,
            openmis_coordination::installation::WriteMode::Blocked
        );
        let publication = Publication::new(
            store.clone(),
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
        let terminal = publication.publish(proof).await.unwrap();
        assert_eq!(
            terminal.state,
            if committed {
                OperationState::Completed
            } else {
                OperationState::Failed
            }
        );
        assert_eq!(terminal.result_body.is_some(), committed);
        fs::write(
            generation.fixture.output.join("release"),
            b"resume old writer",
        )
        .unwrap();
        assert_eq!(
            fs::read(generation.fixture.output.join("held-file")).unwrap(),
            b"original"
        );
        generation.close().await;
    }
}
