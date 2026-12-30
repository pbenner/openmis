use super::*;
use crate::worker::{DispatchOutcome, JobDispatcher, WorkerError};
use openmis_coordination::jobs::JobQueue;
pub struct ModelApplyDispatcher<P, S> {
    coordinator: Arc<Coordinator>,
    services: ModelApplyServices<P, S>,
    kinds: Vec<String>,
}
impl<P: ModelPolicy + 'static, S: SourceReviewer + 'static> ModelApplyDispatcher<P, S> {
    pub fn new(coordinator: Arc<Coordinator>, services: ModelApplyServices<P, S>) -> Self {
        Self {
            coordinator,
            services,
            kinds: vec!["apply_model_preview".into()],
        }
    }
}
impl<P: ModelPolicy + 'static, S: SourceReviewer + 'static> JobDispatcher
    for ModelApplyDispatcher<P, S>
{
    fn kinds(&self) -> &[String] {
        &self.kinds
    }
    async fn dispatch(
        &self,
        _queue: JobQueue,
        claim: Arc<JobClaim>,
    ) -> Result<DispatchOutcome, WorkerError> {
        let result = if let Some(id) = claim.operation_id() {
            self.coordinator.resume_decided(id, &self.services).await
        } else {
            self.services.execute_job(&self.coordinator, &claim).await
        };
        match result {
            Ok(Execution::Resolved(proof)) => {
                self.services
                    .inner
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
