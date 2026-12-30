use super::*;
use openmis_coordination::{
    coordinator::{
        CommitResult, CoordinatorError, CoordinatorEvent, CoordinatorObserver, CoordinatorPoint,
        Execution, Mutation, MutationPlan, Validation, WriteSet,
    },
    operation::OperationRequest,
    transfers::Transfer,
};
use openmis_server::services::transfer_publication::AfsTransferMutation;
use std::sync::atomic::{AtomicBool, Ordering};
pub struct Stop(pub Arc<AtomicBool>);
impl CoordinatorObserver for Stop {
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
struct Work {
    inner: AfsTransferMutation,
    abort: bool,
    stop: Option<TransferStop>,
}
struct TransferStop {
    api: Arc<
        openmis_server::services::transfers::TransferServices<
            openmis_server::services::transfers::NativeTransferAccess,
        >,
    >,
    store: openmis_coordination::control::ControlStore,
    request: OperationRequest,
    expire: bool,
}
impl Mutation for Work {
    fn databases(&self) -> Vec<String> {
        self.inner.databases()
    }
    fn receipt_authorization(&self) -> Option<Value> {
        self.inner.receipt_authorization()
    }
    async fn validate(&mut self, v: &mut Validation) -> Result<MutationPlan, CoordinatorError> {
        self.inner.validate(v).await
    }
    async fn apply(&mut self, w: &mut WriteSet) -> Result<CommitResult, CoordinatorError> {
        self.inner.apply(w).await
    }
    async fn before_prepare(&mut self, w: &mut WriteSet) -> Result<(), CoordinatorError> {
        self.inner.before_prepare(w).await?;
        if let Some(stop) = &self.stop {
            let id = stop
                .request
                .identity
                .target
                .strip_prefix("transfer:")
                .unwrap();
            let status = stop
                .api
                .status(&stop.request.principal, id, 1002)
                .await
                .unwrap();
            assert_eq!(
                status.state,
                openmis_contracts::dto::TransferState::Publishing
            );
            assert!(status.published_resources.is_empty());
            if stop.expire {
                stop.store
                    .expire_transfer(&stop.request.principal, id, 1, 1100)
                    .await
                    .unwrap();
            } else {
                stop.api.cancel(stop.request.clone(), 1002).await.unwrap();
            }
        }
        if self.abort {
            Err(CoordinatorError::Precondition)
        } else {
            Ok(())
        }
    }
}
impl setup::Environment {
    pub async fn execute(
        &self,
        request: OperationRequest,
        inner: AfsTransferMutation,
        abort: bool,
        transfer: &Transfer,
    ) -> openmis_coordination::coordinator::ResolvedOperation {
        let execution = self
            .coordinator
            .execute(
                request,
                Work {
                    inner,
                    abort,
                    stop: None,
                },
                &self.worker,
            )
            .await
            .unwrap();
        let proof = match execution {
            Execution::Resolved(proof) => proof,
            Execution::Pending {
                operation_id,
                error,
            } => {
                assert_eq!(error, CoordinatorError::Interrupted);
                assert!(
                    self.f
                        .store
                        .transfer_published_resources(&self.f.actor, &transfer.id)
                        .await
                        .unwrap()
                        .is_none()
                );
                let Execution::Resolved(proof) = self
                    .coordinator
                    .resume_decided(&operation_id, &self.worker)
                    .await
                    .unwrap()
                else {
                    panic!("decided AFS transfer must recover")
                };
                proof
            }
            _ => panic!("unexpected AFS transfer execution"),
        };
        assert_eq!(
            self.f
                .store
                .transfer(&self.f.actor, &transfer.id)
                .await
                .unwrap()
                .state,
            openmis_domain::transfer::State::Publishing
        );
        proof
    }
}

#[tokio::test]
async fn cancellation_and_expiry_wait_for_verified_native_abort_publication() {
    use openmis_contracts::{Wire, dto};
    use openmis_coordination::operation::{OperationState, RequestIdentity};
    use std::collections::BTreeMap;
    for expire in [false, true] {
        let env = setup::Environment::new().await;
        let target = json!({"kind":"entity_files","owner":{"kind":"objects","id":env.owner},"parent_id":null});
        let (transfer, request, upload) = env
            .upload(
                "stop-intent",
                target,
                &[("stopped", b"private staged bytes")],
            )
            .await;
        let inner = env.worker.prepare(request.clone(), upload).await.unwrap();
        let (access, pool) = admission::access(&env, None).await;
        let (api, chunks) = env.components_with(access, Arc::new(|| 1001)).await;
        let stop_request = OperationRequest {
            principal: env.f.actor.clone(),
            idempotency_key: "stop-native-transfer".into(),
            identity: RequestIdentity {
                operation_id: "cancel_transfer".into(),
                target: format!("transfer:{}", transfer.id),
                payload: json!({}),
                preconditions: BTreeMap::from([(
                    "if-match".into(),
                    format!("\"{}\"", transfer.manifest_revision),
                )]),
            },
        };
        let stop = TransferStop {
            api: api.clone(),
            store: env.f.store.clone(),
            request: stop_request.clone(),
            expire,
        };
        let Execution::Resolved(proof) = env
            .coordinator
            .execute(
                request,
                Work {
                    inner,
                    abort: false,
                    stop: Some(stop),
                },
                &env.worker,
            )
            .await
            .unwrap()
        else {
            panic!("abort must resolve")
        };
        assert_eq!(
            api.status(&env.f.actor, &transfer.id, 1101)
                .await
                .unwrap()
                .state,
            dto::TransferState::Publishing
        );
        let receipt = env.f.publication.publish(proof).await.unwrap();
        assert_eq!(receipt.state, OperationState::Cancelled);
        let status = api.status(&env.f.actor, &transfer.id, 1101).await.unwrap();
        assert_eq!(
            status.state,
            if expire {
                dto::TransferState::Expired
            } else {
                dto::TransferState::Cancelled
            }
        );
        assert!(status.published_resources.is_empty());
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM data_all WHERE code=$1")
            .bind(&env.owner)
            .fetch_one(&env.f.native)
            .await
            .unwrap();
        assert_eq!(count, 0);
        if !expire {
            let replay = api.cancel(stop_request, 1101).await.unwrap();
            assert!(replay.replayed);
            let body =
                dto::OperationResult::from_json(replay.operation.result_body.as_ref().unwrap())
                    .unwrap();
            let value = serde_json::to_value(body).unwrap();
            assert_eq!(value["value"]["state"], "publishing");
        }
        drop(chunks);
        drop(api);
        pool.close().await;
        env.close().await;
    }
}
