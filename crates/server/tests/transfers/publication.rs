//! Control protocol only: byte and native result checks are separate T101/T102 work.
use super::*;
use openmis_coordination::{
    coordinator::{
        CommitResult, Coordinator, CoordinatorError, CoordinatorEvent, CoordinatorLimits,
        CoordinatorObserver, CoordinatorPoint, Execution, Mutation, MutationPlan, ResultVerifier,
        Validation, Verification, WriteSet,
    },
    operation::{OperationLimits, OperationRequest, OperationState, RequestIdentity},
    participant::PgInventory,
    publication::{Publication, ReadLimits},
    storage_participant::StorageInventory,
    transfers::Transfer,
};
use sha2::{Digest, Sha256};
struct Work {
    store: ControlStore,
    transfer: Transfer,
    omit: bool,
    forged: bool,
    abort: bool,
    omit_intent: bool,
    stop: Option<bool>,
}
impl Mutation for Work {
    fn databases(&self) -> Vec<String> {
        vec![]
    }
    async fn validate(&mut self, _: &mut Validation) -> Result<MutationPlan, CoordinatorError> {
        let target = format!("transfer:{}", self.transfer.id);
        Ok(MutationPlan {
            allocated_ids: vec!["fixture-file".into()],
            targets: vec![target.clone()],
            publication_scopes: vec![target],
            storage: BTreeMap::new(),
            storage_trees: BTreeMap::new(),
        })
    }
    async fn apply(&mut self, w: &mut WriteSet) -> Result<CommitResult, CoordinatorError> {
        if !self.omit {
            self.store
                .bind_transfer_operation(w.operation_id(), w.epoch(), 1002)
                .await
                .map_err(|_| CoordinatorError::Precondition)?;
            self.store
                .bind_transfer_operation(w.operation_id(), w.epoch(), 1002)
                .await
                .map_err(|_| CoordinatorError::Precondition)?;
            assert_eq!(
                self.store
                    .stop_transfer("alice", &self.transfer.id, false, 1003, 1)
                    .await
                    .unwrap_err(),
                Error::Precondition
            );
            assert_eq!(
                self.store
                    .stop_transfer("alice", &self.transfer.id, true, 1100, 1)
                    .await
                    .unwrap_err(),
                Error::Precondition
            );
        }
        let t = &self.transfer;
        let checksum = format!("{:x}", Sha256::digest([]));
        let body = json!({"kind":"transfer","value":{"id":t.id,"revision":t.manifest_revision,"target":t.identity["target"],"state":"committed","chunk_bytes":8388608,"files":[{"file_key":"empty","logical_path":"empty.txt","size_bytes":"0","first_chunk_index":"0","chunk_count":"0","sha256":if self.forged {"a".repeat(64)}else{checksum}}],"received_chunks":"0","expires_at":"1970-01-01T00:18:20Z","operation_id":w.operation_id(),"published_resources":[{"kind":"entity_file","id":"fixture-file"}]}});
        dto::Transfer::from_json(&body["value"].to_string()).unwrap();
        if !self.omit && !self.omit_intent {
            let intent = openmis_coordination::transfers::PublicationIntent {
                transfer_id: t.id.clone(),
                resources: serde_json::from_value(body["value"]["published_resources"].clone())
                    .unwrap(),
                format: "controlled-transfer-fixture/1".into(),
                verification: json!({"native_writer_used":false}),
            };
            self.store
                .stage_transfer_publication(w.operation_id(), w.epoch(), &intent)
                .await
                .unwrap();
            self.store
                .stage_transfer_publication(w.operation_id(), w.epoch(), &intent)
                .await
                .unwrap();
            let mut changed = intent.clone();
            changed.verification["fixture_input"] = json!("changed");
            assert_eq!(
                self.store
                    .stage_transfer_publication(w.operation_id(), w.epoch(), &changed)
                    .await
                    .unwrap_err(),
                Error::Conflict
            );
            assert_eq!(
                self.store
                    .transfer_publication_intent(w.operation_id())
                    .await
                    .unwrap(),
                Some(intent)
            );
        }
        Ok(CommitResult {
            body: body.to_string(),
            identity: json!({"kind":"transfer","id":t.id}),
        })
    }
    async fn before_prepare(&mut self, _: &mut WriteSet) -> Result<(), CoordinatorError> {
        if let Some(expire) = self.stop {
            if expire {
                assert_eq!(
                    self.store
                        .expire_transfer("alice", &self.transfer.id, 1, 1100)
                        .await
                        .unwrap()
                        .state,
                    State::Publishing
                );
            } else {
                let api = service(self.store.clone(), Access(Arc::new(AtomicBool::new(true))));
                let request =
                    stopping::cancel_request(&self.transfer, "cancel-publishing-transfer");
                let receipt = api.cancel(request.clone(), 1003).await.unwrap();
                let body: Value =
                    serde_json::from_str(receipt.operation.result_body.as_ref().unwrap()).unwrap();
                assert_eq!(body["value"]["state"], "publishing");
                assert_eq!(
                    api.cancel(request, 1004).await.unwrap().operation.id,
                    receipt.operation.id
                );
            }
        }
        if self.abort {
            Err(CoordinatorError::Precondition)
        } else {
            Ok(())
        }
    }
}
struct Verified;
impl ResultVerifier for Verified {
    async fn verify(&self, _: &Verification<'_>) -> Result<(), CoordinatorError> {
        Ok(())
    }
}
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
async fn coordinator(store: &ControlStore, interrupt: bool) -> Coordinator {
    Coordinator::open(
        store.clone(),
        1,
        PgInventory::connect(vec![
            openmis_coordination::participant::PgParticipantSettings {
                resource: "transfer-fixture-participant".into(),
                database_url: std::env::var("OPENMIS_PARTICIPANT_A_URL")
                    .expect("Explicit fixture participant required"),
                database: std::env::var("OPENMIS_PARTICIPANT_A_DATABASE").unwrap(),
                role: std::env::var("OPENMIS_PARTICIPANT_A_ROLE").unwrap(),
                system_identifier: std::env::var("OPENMIS_PARTICIPANT_A_SYSTEM_IDENTIFIER")
                    .unwrap(),
                prepare_budget: 32,
                max_connections: 2,
                statement_timeout_seconds: 5,
            },
        ])
        .await
        .unwrap(),
        StorageInventory::open(store.clone(), vec![], None)
            .await
            .unwrap(),
        CoordinatorLimits {
            operations: OperationLimits {
                max_pending: 64,
                max_request_bytes: 65536,
                max_targets: 64,
            },
            max_active: 2,
            max_result_bytes: 65536,
        },
        if interrupt {
            Some(Arc::new(Interrupt))
        } else {
            None
        },
    )
    .await
    .unwrap()
}
#[tokio::test]
async fn transfer_publication_is_bound_to_one_operation_and_visible_only_with_its_receipt() {
    let f = isolated::create().await;
    let api = service(f.store.clone(), Access(Arc::new(AtomicBool::new(true))));
    let publication = Publication::new(
        f.store.clone(),
        ReadLimits {
            max_resources: 64,
            max_response_bytes: 65536,
            max_active_reads: 8,
            max_wait: Duration::ZERO,
            poll_interval: Duration::from_millis(10),
            deadline: Duration::from_secs(10),
        },
    )
    .unwrap();
    for (name, omit, forged, abort, interrupt, omit_intent) in [
        ("commit", false, false, false, false, false),
        ("recovery", false, false, false, true, false),
        ("abort", false, false, true, false, false),
        ("missing", true, false, false, false, false),
        ("forged", false, true, false, false, false),
        ("missing-intent", false, false, false, false, true),
        ("cancel", false, false, false, false, false),
        ("expire", false, false, false, false, false),
    ] {
        let stop = match name {
            "cancel" => Some(false),
            "expire" => Some(true),
            _ => None,
        };
        let input = decode(
            json!({"target":{"kind":"entity_files","owner":{"kind":"objects","id":"owner"},"parent_id":null},"files":[{"file_key":"empty","logical_path":"empty.txt","size_bytes":"0"}]}),
        );
        let t = api
            .create(
                "alice",
                &format!("publication-request-{name}"),
                &input,
                1000,
            )
            .await
            .unwrap();
        let checksum = format!("{:x}", Sha256::digest([]));
        f.store
            .seal_transfer(
                "alice",
                &t.id,
                &t.manifest_revision,
                &BTreeMap::from([("empty".into(), checksum.clone())]),
                1001,
                1,
            )
            .await
            .unwrap();
        let request = OperationRequest {
            principal: "alice".into(),
            idempotency_key: format!("finalize-request-{name}"),
            identity: RequestIdentity {
                operation_id: "finalize_transfer".into(),
                target: format!("transfer:{}", t.id),
                payload: json!({"manifest_revision":t.manifest_revision,"file_checksums":[{"file_key":"empty","sha256":checksum}]}),
                preconditions: BTreeMap::new(),
            },
        };
        let worker = coordinator(&f.store, interrupt).await;
        let work = || Work {
            store: f.store.clone(),
            transfer: t.clone(),
            omit,
            forged,
            abort,
            omit_intent,
            stop,
        };
        let executed = worker
            .execute(request.clone(), work(), &Verified)
            .await
            .unwrap();
        let proof = if let Execution::Pending { operation_id, .. } = executed {
            assert!(interrupt);
            assert_eq!(
                f.store.transfer("alice", &t.id).await.unwrap().state,
                State::Publishing
            );
            assert!(matches!(
                api.cancel(stopping::cancel_request(&t, "decided-cancel-request"), 1003)
                    .await,
                Err(openmis_coordination::transfers::StopError::TooLate)
            ));
            assert!(matches!(
                f.store.expire_transfer("alice", &t.id, 1, 1101).await,
                Err(openmis_coordination::transfers::StopError::TooLate)
            ));
            assert_eq!(
                f.store
                    .stop_transfer("alice", &t.id, false, 1101, 1)
                    .await
                    .unwrap_err(),
                Error::Precondition
            );
            drop(worker);
            let resumed = coordinator(&f.store, false).await;
            let Execution::Resolved(proof) = resumed
                .resume_decided(&operation_id, &Verified)
                .await
                .unwrap()
            else {
                panic!("must resolve decided work")
            };
            proof
        } else if let Execution::Resolved(proof) = executed {
            proof
        } else {
            panic!("fresh request cannot replay")
        };
        assert_eq!(
            f.store.transfer("alice", &t.id).await.unwrap().state,
            if omit {
                State::Staged
            } else {
                State::Publishing
            }
        );
        assert_eq!(
            f.store
                .transfer_published_resources("alice", &t.id)
                .await
                .unwrap(),
            None
        );
        let receipt = publication.publish(proof).await.unwrap();
        let final_state = if omit {
            State::Staged
        } else if let Some(expire) = stop {
            if expire {
                State::Expired
            } else {
                State::Cancelled
            }
        } else if forged || abort || omit_intent {
            State::Failed
        } else {
            State::Committed
        };
        assert_eq!(
            f.store.transfer("alice", &t.id).await.unwrap().state,
            final_state
        );
        assert_eq!(
            receipt.state,
            if stop.is_some() {
                OperationState::Cancelled
            } else if forged || abort || omit || omit_intent {
                OperationState::Failed
            } else {
                OperationState::Completed
            }
        );
        if forged || omit || omit_intent {
            assert_eq!(
                receipt.error_code.as_deref(),
                Some("invalid_transfer_publication")
            );
        }
        let replay = coordinator(&f.store, false)
            .await
            .execute(request, work(), &Verified)
            .await
            .unwrap();
        let Execution::Replay(replay) = replay else {
            panic!("must replay")
        };
        assert_eq!(replay.id, receipt.id);
        assert_eq!(replay.result_body, receipt.result_body);
        let resources = f
            .store
            .transfer_published_resources("alice", &t.id)
            .await
            .unwrap();
        assert_eq!(resources.is_some(), final_state == State::Committed);
        assert_eq!(
            f.store
                .transfer_published_resources("bob", &t.id)
                .await
                .unwrap_err(),
            Error::NotFound
        );
        if final_state == State::Committed {
            let expected = vec![openmis_coordination::transfers::PublishedResource {
                kind: openmis_coordination::transfers::PublishedKind::EntityFile,
                id: "fixture-file".into(),
            }];
            assert_eq!(resources, Some(expected.clone()));
            sqlx::query("UPDATE openmis_control.operation SET completed_at=clock_timestamp()-interval '8 days' WHERE id=$1")
                .bind(&receipt.id).execute(&f.admin).await.unwrap();
            assert_eq!(f.store.prune_operation_results(100).await.unwrap(), 1);
            assert_eq!(
                f.store
                    .transfer_published_resources("alice", &t.id)
                    .await
                    .unwrap(),
                Some(expected)
            );
            for statement in [
                "UPDATE openmis_control.transfer_publication SET resources='[]' WHERE transfer_id=$1",
                "DELETE FROM openmis_control.transfer_publication WHERE transfer_id=$1",
                "UPDATE openmis_control.transfer_result_intent SET document='{}' WHERE transfer_id=$1",
                "DELETE FROM openmis_control.transfer_result_intent WHERE transfer_id=$1",
            ] {
                assert!(
                    sqlx::query(sqlx::AssertSqlSafe(statement))
                        .bind(&t.id)
                        .execute(&f.admin)
                        .await
                        .is_err()
                );
            }
        }
    }
}
