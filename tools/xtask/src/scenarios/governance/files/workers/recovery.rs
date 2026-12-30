//! Recovery delegates to production read-only verifiers. It never constructs a
//! Coordinator or resubmits the business mutation under a new generation.
use super::*;
use openmis_contracts::{Wire, dto};
use openmis_coordination::{
    coordinator::{CoordinatorError, Execution, ResultVerifier, Verification},
    recovery::Recovery,
};
use serde_json::{Value, json};

struct Verifier<'a> {
    services: &'a Services,
    context: &'a Context,
}
impl ResultVerifier for Verifier<'_> {
    async fn verify(&self, v: &Verification<'_>) -> Result<(), CoordinatorError> {
        let files = self.services;
        let tickets = self
            .context
            .store
            .participants(&v.operation.id, v.operation.owner_epoch)
            .await?;
        if !tickets
            .iter()
            .any(|t| t.resource() == files.dependencies.storage.resource())
        {
            return Err(CoordinatorError::Verification);
        }
        if v.operation.operation_id == "finalize_transfer" {
            let id = v
                .operation
                .target
                .strip_prefix("transfer:")
                .ok_or(CoordinatorError::Verification)?;
            let transfer = self
                .context
                .store
                .transfer(&v.operation.principal, id)
                .await
                .map_err(|_| CoordinatorError::Verification)?;
            if transfer.resource != files.dependencies.storage.resource() {
                return Err(CoordinatorError::Verification);
            }
            let target = dto::TransferTarget::from_json(&transfer.identity["target"].to_string())
                .map_err(|_| CoordinatorError::Verification)?;
            if matches!(target, dto::TransferTarget::DatasetRegistration { .. }) {
                files
                    .dataset_worker(self.context)
                    .await
                    .map_err(|_| CoordinatorError::Unavailable)?
                    .verify(v)
                    .await
            } else {
                files
                    .afs_worker()
                    .await
                    .map_err(|_| CoordinatorError::Unavailable)?
                    .verify(v)
                    .await
            }
        } else if openmis_coordination::file_mutations::OPERATIONS
            .contains(&v.operation.operation_id.as_str())
        {
            files
                .file_worker()
                .await
                .map_err(|_| CoordinatorError::Unavailable)?
                .verify(v)
                .await
        } else {
            Err(CoordinatorError::Verification)
        }
    }
}
impl Services {
    pub async fn recover(
        &self,
        context: &Context,
        epoch: i64,
        recovery: &Recovery,
        operation: &str,
        kind: &str,
    ) -> Result<Value, String> {
        if kind != "finalize_transfer"
            && !openmis_coordination::file_mutations::OPERATIONS.contains(&kind)
        {
            return Err("Unsupported file recovery operation".into());
        }
        context
            .queue
            .reconcile_terminal(64)
            .await
            .map_err(|_| "Recovery reconciliation failed")?;
        context
            .queue
            .reclaim_fenced(epoch)
            .await
            .map_err(|_| "Unfenced file jobs cannot transfer")?;
        let owner = context
            .queue
            .new_worker_identity()
            .await
            .map_err(|_| "Recovery identity unavailable")?;
        let claim = context
            .queue
            .claim_recovery(epoch, &owner, &[kind.to_owned()])
            .await
            .map_err(|_| "File recovery claim rejected")?;
        if let Some(claim) = &claim
            && (claim.id() != operation || claim.operation_id() != Some(operation))
        {
            return Err("File recovery identity mismatch".into());
        }
        if claim.is_none()
            && recovery
                .pending(None, 64)
                .await
                .map_err(|_| "Recovery inventory unavailable")?
                .iter()
                .any(|id| id == operation)
        {
            return Err(
                "Pending file recovery requires a fresh physically fenced job claim".into(),
            );
        }
        let work = async {
            let execution = recovery
                .recover(
                    operation,
                    &Verifier {
                        services: self,
                        context,
                    },
                )
                .await
                .map_err(|_| "File recovery failed")?;
            let receipt = match execution {
                Execution::Resolved(proof) if claim.is_some() => context
                    .publication
                    .publish(proof)
                    .await
                    .map_err(|_| "Recovered file publication failed")?,
                Execution::Replay(r) if r.state.terminal() => *r,
                Execution::Pending { error, .. } => {
                    return Err(format!("File recovery remains unresolved: {error}"));
                }
                _ => return Err("File recovery lacks an exact job claim".into()),
            };
            if let Some(claim) = &claim {
                context
                    .queue
                    .finish(claim)
                    .await
                    .map_err(|_| "File receipt reconciliation failed")?;
            }
            context
                .queue
                .reconcile_terminal(64)
                .await
                .map_err(|_| "Final file reconciliation failed")?;
            let pending = recovery
                .pending(None, 64)
                .await
                .map_err(|_| "Recovery inventory unavailable")?;
            if !pending.is_empty() {
                return Err("Unresolved file operations remain".into());
            }
            Ok(
                json!({"format":"openmis.governance-recovery/1","fixture_only":true,"operation_id":operation,
            "receipt_state":receipt.state,"pending_operations":pending,"recovery_epoch":epoch,"business_resubmissions":0,"compatibility_certified":false}),
            )
        };
        if let Some(claim) = &claim {
            openmis_server::worker::maintain_claim(
                &context.queue,
                claim,
                Duration::from_secs(u64::from(context.queue.lease_seconds()) / 4),
                Duration::from_secs(3600),
                work,
            )
            .await
            .map_err(|error| format!("File recovery lease maintenance failed: {error}"))?
        } else {
            work.await
        }
    }
}
