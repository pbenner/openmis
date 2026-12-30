//! Durable dispatch always checks an existing decision before touching staging.
use super::*;
use crate::{
    services::{chunks::ChunkServices, transfers::TransferAccess},
    worker::{DispatchOutcome, JobDispatcher, WorkerError},
};
use openmis_contracts::{Wire, dto};
use openmis_coordination::{
    coordinator::{Coordinator, Execution, ResultVerifier, Verification},
    jobs::{JobClaim, JobQueue},
    publication::Publication,
};
use std::collections::BTreeMap;

pub struct TransferDispatcher<A> {
    control: ControlStore,
    coordinator: Arc<Coordinator>,
    publication: Publication,
    chunks: Arc<ChunkServices<A>>,
    datasets: BTreeMap<String, DatasetTransferServices>,
    afs: BTreeMap<String, AfsTransferServices>,
    kinds: Vec<String>,
}
impl<A: TransferAccess> TransferDispatcher<A> {
    pub fn new(
        control: ControlStore,
        coordinator: Arc<Coordinator>,
        publication: Publication,
        chunks: Arc<ChunkServices<A>>,
        datasets: Vec<DatasetTransferServices>,
        afs: Vec<AfsTransferServices>,
    ) -> Result<Self, CoordinatorError> {
        if datasets.len() + afs.len() == 0 || datasets.len() > 256 || afs.len() > 256 {
            return Err(CoordinatorError::Invalid);
        }
        let dataset_count = datasets.len();
        let afs_count = afs.len();
        let datasets: BTreeMap<_, _> = datasets
            .into_iter()
            .map(|s| (s.storage.resource().to_owned(), s))
            .collect();
        let afs: BTreeMap<_, _> = afs
            .into_iter()
            .map(|s| (s.resource().to_owned(), s))
            .collect();
        if datasets.len() != dataset_count || afs.len() != afs_count {
            return Err(CoordinatorError::Invalid);
        }
        Ok(Self {
            control,
            coordinator,
            publication,
            chunks,
            datasets,
            afs,
            kinds: vec!["finalize_transfer".into()],
        })
    }
    async fn execute(&self, claim: &JobClaim) -> Result<Execution, CoordinatorError> {
        if claim.kind() != "finalize_transfer" {
            return Err(CoordinatorError::Invalid);
        }
        if let Some(execution) = self.coordinator.resume_existing_job(claim, self).await? {
            return Ok(execution);
        }
        let request = claim
            .request()
            .map_err(|_| CoordinatorError::Invalid)?
            .clone();
        let id = request
            .identity
            .target
            .strip_prefix("transfer:")
            .ok_or(CoordinatorError::Invalid)?;
        let body = dto::FinalizeTransferRequest::from_json(&request.identity.payload.to_string())
            .map_err(|_| CoordinatorError::Invalid)?;
        let mut checksums = BTreeMap::new();
        for item in body.file_checksums {
            if checksums.insert(item.file_key, item.sha256).is_some() {
                return Err(CoordinatorError::Invalid);
            }
        }
        let transfer = self
            .control
            .transfer(&request.principal, id)
            .await
            .map_err(transfer_error)?;
        let dataset = target_kind(&transfer)?;
        // Check service availability before any assembly creates private files.
        if if dataset {
            !self.datasets.contains_key(&transfer.resource)
        } else {
            !self.afs.contains_key(&transfer.resource)
        } {
            return Err(CoordinatorError::Unavailable);
        }
        let upload = self
            .chunks
            .verify(
                &request.principal,
                id,
                &body.manifest_revision.0,
                &checksums,
            )
            .await
            .map_err(transfer_error)?;
        let execution = if dataset {
            let services = &self.datasets[&transfer.resource];
            let work = services.prepare(request, upload).await?;
            self.coordinator.execute_job(claim, work, self).await?
        } else {
            let services = &self.afs[&transfer.resource];
            let work = services.prepare(request, upload).await?;
            self.coordinator.execute_job(claim, work, self).await?
        };
        // Admission can race a retry; honor its persisted decision as well.
        if let Execution::Replay(record) = &execution
            && !record.state.terminal()
        {
            return self.coordinator.resume_decided(&record.id, self).await;
        }
        Ok(execution)
    }
}
fn target_kind(transfer: &Transfer) -> Result<bool, CoordinatorError> {
    let target = dto::TransferTarget::from_json(&transfer.identity["target"].to_string())
        .map_err(|_| CoordinatorError::Verification)?;
    Ok(matches!(
        target,
        dto::TransferTarget::DatasetRegistration { .. }
    ))
}
impl<A: TransferAccess> ResultVerifier for TransferDispatcher<A> {
    async fn verify(&self, v: &Verification<'_>) -> Result<(), CoordinatorError> {
        if v.operation.operation_id != "finalize_transfer" {
            return Err(CoordinatorError::Verification);
        }
        let id = v
            .operation
            .target
            .strip_prefix("transfer:")
            .ok_or(CoordinatorError::Verification)?;
        let transfer = self
            .control
            .transfer(&v.operation.principal, id)
            .await
            .map_err(transfer_error)?;
        if target_kind(&transfer)? {
            self.datasets
                .get(&transfer.resource)
                .ok_or(CoordinatorError::Unavailable)?
                .verify(v)
                .await
        } else {
            self.afs
                .get(&transfer.resource)
                .ok_or(CoordinatorError::Unavailable)?
                .verify(v)
                .await
        }
    }
}
impl<A: TransferAccess + 'static> JobDispatcher for TransferDispatcher<A> {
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
