use super::{mutation::NativeMutation, *};
use crate::worker::{DispatchOutcome, JobDispatcher, WorkerError};
use openmis_coordination::{
    coordinator::{Coordinator, Execution},
    jobs::{JobClaim, JobQueue},
};
use std::sync::Arc;

pub struct NativeDispatcher {
    coordinator: Arc<Coordinator>,
    services: NativeServices,
    kinds: Vec<String>,
}
impl NativeDispatcher {
    pub fn new(coordinator: Arc<Coordinator>, services: NativeServices) -> Self {
        Self {
            coordinator,
            services,
            kinds: [
                "create_entity",
                "update_entity",
                "delete_entity",
                "restore_entity",
                "change_entity_lifecycle",
                "create_relation",
                "delete_relation",
            ]
            .into_iter()
            .map(str::to_owned)
            .collect(),
        }
    }
}
impl JobDispatcher for NativeDispatcher {
    fn kinds(&self) -> &[String] {
        &self.kinds
    }
    async fn dispatch(
        &self,
        _queue: JobQueue,
        claim: Arc<JobClaim>,
    ) -> Result<DispatchOutcome, WorkerError> {
        let execution = if let Some(id) = claim.operation_id() {
            self.coordinator.resume_decided(id, &self.services).await
        } else {
            let request = claim.request().map_err(|_| WorkerError::Protocol)?.clone();
            self.coordinator
                .execute_job(
                    &claim,
                    NativeMutation {
                        services: self.services.clone(),
                        request,
                        plan: None,
                        notification: None,
                        authorization: None,
                        guidance: None,
                    },
                    &self.services,
                )
                .await
        };
        match execution {
            Ok(Execution::Resolved(proof)) => {
                self.services
                    .publication
                    .publish(proof)
                    .await
                    .map_err(|_| WorkerError::QueueUnavailable)?;
                Ok(DispatchOutcome::Completed)
            }
            Ok(Execution::Replay(record)) if record.state.terminal() => {
                Ok(DispatchOutcome::Completed)
            }
            Ok(Execution::Replay(_) | Execution::Pending { .. }) => Ok(DispatchOutcome::Recovering),
            Err(CoordinatorError::Business(code)) => Ok(DispatchOutcome::Rejected(code)),
            Err(CoordinatorError::Invalid) => {
                Ok(DispatchOutcome::Rejected("invalid_request".into()))
            }
            Err(CoordinatorError::Precondition) => {
                Ok(DispatchOutcome::Rejected("precondition_failed".into()))
            }
            Err(CoordinatorError::Conflict) => Ok(DispatchOutcome::Rejected("conflict".into())),
            Err(CoordinatorError::StaleOwner) => Err(WorkerError::StaleOwnership),
            Err(_) => Err(WorkerError::QueueUnavailable),
        }
    }
}
