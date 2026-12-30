use super::*;
use crate::{
    coordinator::ResolvedOperation,
    operation::{self, OperationRecord, OperationState, Outcome, PublicationPermit},
};
use sha2::{Digest, Sha256};

impl Publication {
    /// Complete the receipt and release all read/write/path barriers in the same
    /// control transaction, using an opaque proof of native result verification.
    pub async fn publish(
        &self,
        proof: ResolvedOperation,
    ) -> Result<OperationRecord, PublicationError> {
        tokio::time::timeout(self.limits.deadline, self.publish_inner(proof))
            .await
            .map_err(|_| PublicationError::Unavailable)?
    }
    async fn publish_inner(
        &self,
        proof: ResolvedOperation,
    ) -> Result<OperationRecord, PublicationError> {
        let mut tx = self
            .store
            .pool
            .begin()
            .await
            .map_err(|_| PublicationError::Unavailable)?;
        crate::participant::lock_operation(&mut tx, &proof.id, proof.epoch, true)
            .await
            .map_err(|_| PublicationError::StaleOwner)?;
        let record = operation::load(&mut tx, &proof.id)
            .await?
            .ok_or(PublicationError::Invalid)?;
        if !record.coordinated || record.decision != Some(proof.outcome) {
            return Err(PublicationError::Verification);
        }
        if record.state.terminal() {
            return Ok(record);
        }
        let (resolving, terminal, participant) = if proof.outcome == Outcome::Commit {
            (
                OperationState::Committing,
                OperationState::Completed,
                "committed",
            )
        } else {
            (
                OperationState::Aborting,
                if record.cancel_requested {
                    OperationState::Cancelled
                } else {
                    OperationState::Failed
                },
                "aborted",
            )
        };
        if record.state != resolving || !record.state.allows(terminal) {
            return Err(PublicationError::Verification);
        }
        let resolved:bool=sqlx::query_scalar("SELECT participants_declared AND NOT EXISTS(SELECT 1 FROM openmis_control.participant WHERE operation_id=$1 AND state<>$2) FROM openmis_control.operation WHERE id=$1")
            .bind(&proof.id).bind(participant).fetch_one(&mut *tx).await.map_err(|_|PublicationError::Unavailable)?;
        if !resolved {
            return Err(PublicationError::Verification);
        }
        let mut targets: Vec<String> = sqlx::query_scalar(
            "SELECT resource FROM openmis_control.resource_write WHERE operation_id=$1",
        )
        .bind(&proof.id)
        .fetch_all(&mut *tx)
        .await
        .map_err(|_| PublicationError::Unavailable)?;
        let mut scopes: Vec<String> = sqlx::query_scalar(
            "SELECT resource FROM openmis_control.publication_barrier WHERE operation_id=$1",
        )
        .bind(&proof.id)
        .fetch_all(&mut *tx)
        .await
        .map_err(|_| PublicationError::Unavailable)?;
        targets.sort();
        scopes.sort();
        if targets != record.targets || scopes != record.publication_scopes || scopes.is_empty() {
            return Err(PublicationError::Verification);
        }
        let decision=sqlx::query("SELECT d.outcome,d.result_digest,d.result_identity,d.error_code,o.intended_result_body FROM openmis_control.decision d JOIN openmis_control.operation o ON o.id=d.operation_id WHERE d.operation_id=$1")
            .bind(&proof.id).fetch_one(&mut *tx).await.map_err(|_|PublicationError::Unavailable)?;
        if decision.get::<&str, _>("outcome") != proof.outcome.as_str() {
            return Err(PublicationError::Verification);
        }
        let body: Option<String> = decision.get("intended_result_body");
        let identity: Option<serde_json::Value> = decision.get("result_identity");
        let error: Option<String> = decision.get("error_code");
        if proof.outcome == Outcome::Commit {
            let body = body.as_ref().ok_or(PublicationError::Verification)?;
            if identity.is_none()
                || Some(Sha256::digest(body.as_bytes()).to_vec())
                    != decision.get::<Option<Vec<u8>>, _>("result_digest")
            {
                return Err(PublicationError::Verification);
            }
        } else if error.is_none() {
            return Err(PublicationError::Verification);
        }
        let permit = PublicationPermit {
            operation_id: proof.id,
            epoch: proof.epoch,
        };
        // Epoch is checked under the installation lock held by lock_operation.
        if permit.epoch != record.owner_epoch {
            return Err(PublicationError::StaleOwner);
        }
        if proof.outcome == Outcome::Commit {
            crate::model_activation::publish_in(
                &mut tx,
                &record,
                body.as_deref(),
                identity.as_ref(),
            )
            .await
            .map_err(|e| match e {
                crate::management::ManagementError::Unavailable => PublicationError::Unavailable,
                _ => PublicationError::Verification,
            })?;
        }
        if proof.outcome == Outcome::Commit {
            crate::process_submission::publish_in(
                &mut tx,
                &record,
                body.as_deref(),
                identity.as_ref(),
            )
            .await
            .map_err(|e| match e {
                crate::management::ManagementError::Unavailable => PublicationError::Unavailable,
                _ => PublicationError::Verification,
            })?;
        }
        if proof.outcome == Outcome::Commit {
            crate::file_identities::publish_in(&mut tx, &record)
                .await
                .map_err(|error| match error {
                    crate::management::ManagementError::Unavailable => {
                        PublicationError::Unavailable
                    }
                    _ => PublicationError::Verification,
                })?;
            crate::file_extensions::publish_in(
                &mut tx,
                &record,
                body.as_deref(),
                identity.as_ref(),
            )
            .await
            .map_err(|e| match e {
                crate::management::ManagementError::Unavailable => PublicationError::Unavailable,
                _ => PublicationError::Verification,
            })?;
        }
        crate::transfers::publish_in(
            &mut tx,
            &record,
            proof.outcome,
            body.as_deref(),
            identity.as_ref(),
        )
        .await
        .map_err(|e| match e {
            crate::transfers::Error::Unavailable => PublicationError::Unavailable,
            _ => PublicationError::Verification,
        })?;
        sqlx::query("UPDATE openmis_control.publication_version SET version=version+1 WHERE resource=ANY($1)").bind(&scopes).execute(&mut *tx).await.map_err(|_|PublicationError::Unavailable)?;
        sqlx::query("DELETE FROM openmis_control.publication_barrier WHERE operation_id=$1")
            .bind(&permit.operation_id)
            .execute(&mut *tx)
            .await
            .map_err(|_| PublicationError::Unavailable)?;
        sqlx::query("DELETE FROM openmis_control.resource_write WHERE operation_id=$1")
            .bind(&permit.operation_id)
            .execute(&mut *tx)
            .await
            .map_err(|_| PublicationError::Unavailable)?;
        sqlx::query("DELETE FROM openmis_control.storage_claim WHERE operation_id=$1")
            .bind(&permit.operation_id)
            .execute(&mut *tx)
            .await
            .map_err(|_| PublicationError::Unavailable)?;
        sqlx::query("UPDATE openmis_control.operation SET state=$2,revision=revision+1,result_body=$3,result_identity=$4,error_code=$5,intended_result_body=NULL,updated_at=clock_timestamp(),completed_at=clock_timestamp() WHERE id=$1")
            .bind(&permit.operation_id).bind(terminal.as_str()).bind(body).bind(identity).bind(error).execute(&mut *tx).await.map_err(|_|PublicationError::Unavailable)?;
        let result = operation::load(&mut tx, &permit.operation_id)
            .await?
            .ok_or(PublicationError::Unavailable)?;
        tx.commit()
            .await
            .map_err(|_| PublicationError::Unavailable)?;
        Ok(result)
    }
}
