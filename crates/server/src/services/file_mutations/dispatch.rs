use super::*;
use crate::worker::{DispatchOutcome, JobDispatcher, WorkerError};
use openmis_coordination::{
    control::ControlStore,
    coordinator::{Coordinator, Execution, ResultVerifier, Verification},
    file_mutations::OPERATIONS,
    jobs::{JobClaim, JobQueue},
    publication::Publication,
};

pub struct FileMutationDispatcher {
    control: ControlStore,
    coordinator: Arc<Coordinator>,
    publication: Publication,
    services: BTreeMap<String, FileMutationServices>,
    kinds: Vec<String>,
}
impl FileMutationDispatcher {
    pub fn new(
        control: ControlStore,
        coordinator: Arc<Coordinator>,
        publication: Publication,
        services: Vec<FileMutationServices>,
    ) -> Result<Self, CoordinatorError> {
        if services.is_empty() || services.len() > 256 {
            return Err(CoordinatorError::Invalid);
        }
        let count = services.len();
        let services: BTreeMap<_, _> = services
            .into_iter()
            .map(|s| (s.resource().to_owned(), s))
            .collect();
        if services.len() != count {
            return Err(CoordinatorError::Invalid);
        }
        Ok(Self {
            control,
            coordinator,
            publication,
            services,
            kinds: OPERATIONS.iter().map(|s| (*s).into()).collect(),
        })
    }
    async fn execute(&self, claim: &JobClaim) -> Result<Execution, CoordinatorError> {
        if !OPERATIONS.contains(&claim.kind()) {
            return Err(CoordinatorError::Invalid);
        }
        if let Some(execution) = self.coordinator.resume_existing_job(claim, self).await? {
            return Ok(execution);
        }
        let request = claim
            .request()
            .map_err(|_| CoordinatorError::Invalid)?
            .clone();
        let resolver = self
            .services
            .values()
            .next()
            .ok_or(CoordinatorError::Unavailable)?;
        let resource = resolver.route_resource(&request).await?;
        let services = self
            .services
            .get(&resource)
            .ok_or(CoordinatorError::Unavailable)?;
        let work = services.prepare(request).await?;
        let execution = self.coordinator.execute_job(claim, work, self).await?;
        if let Execution::Replay(record) = &execution
            && !record.state.terminal()
        {
            return self.coordinator.resume_decided(&record.id, self).await;
        }
        Ok(execution)
    }
}
impl FileMutationServices {
    async fn route_resource(&self, request: &OperationRequest) -> Result<String, CoordinatorError> {
        let owner = match FileCommand::parse(request)? {
            FileCommand::Directory { owner, .. } | FileCommand::Snapshot { owner, .. } => owner,
            FileCommand::DeleteSnapshot(source) => {
                self.deps
                    .control
                    .file_snapshot(&source.id)
                    .await
                    .map_err(control_error)?
                    .ok_or_else(|| CoordinatorError::Business("not_found".into()))?
                    .manifest
                    .owner
            }
            FileCommand::Move { source, .. }
            | FileCommand::Copy { source, .. }
            | FileCommand::Restore { source, .. }
            | FileCommand::Annotation { source, .. }
            | FileCommand::Trash(source)
            | FileCommand::Purge(source) => {
                return Ok(self
                    .deps
                    .control
                    .file_binding(&source.id)
                    .await
                    .map_err(control_error)?
                    .ok_or_else(|| CoordinatorError::Business("not_found".into()))?
                    .resource);
            }
        };
        let view = self
            .deps
            .reads
            .owner_view(
                &request.principal,
                (self.clock)(),
                &super::preparation::domain(&owner)?,
            )
            .await
            .map_err(read_error)?;
        Ok(self.deps.catalog.location_for(&view.owner)?.resource)
    }
}
impl ResultVerifier for FileMutationDispatcher {
    async fn verify(&self, v: &Verification<'_>) -> Result<(), CoordinatorError> {
        let tickets = self
            .control
            .participants(&v.operation.id, v.operation.owner_epoch)
            .await?;
        let selected: Vec<_> = tickets
            .iter()
            .filter_map(|t| self.services.get(t.resource()))
            .collect();
        let [service] = selected.as_slice() else {
            return Err(CoordinatorError::Verification);
        };
        service.verify(v).await
    }
}
impl JobDispatcher for FileMutationDispatcher {
    fn kinds(&self) -> &[String] {
        &self.kinds
    }
    async fn dispatch(
        &self,
        _queue: JobQueue,
        claim: Arc<JobClaim>,
    ) -> Result<DispatchOutcome, WorkerError> {
        match self.execute(&claim).await {
            Ok(Execution::Resolved(proof)) => {
                self.publication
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
