use super::*;
/// Verify the exact worker lease before expensive staging or recovery I/O.
pub(crate) async fn check_claim(
    store: &ControlStore,
    claim: &JobClaim,
) -> Result<(), OperationError> {
    let valid: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM openmis_control.job WHERE id=$1 AND epoch=$2 AND owner=$3 AND attempt=$4 AND state IN ('running','recovering') AND lease_until>clock_timestamp() AND ($5::text IS NULL OR operation_id=$5))")
        .bind(claim.id()).bind(claim.epoch()).bind(&claim.owner).bind(claim.attempt()).bind(claim.operation_id()).fetch_one(&store.pool).await.map_err(|_|OperationError::Unavailable)?;
    if valid {
        Ok(())
    } else {
        Err(OperationError::StaleOwner)
    }
}
/// A draining job must still own its accepted request before native validation.
/// attach() repeats this check under the final admission transaction.
pub(crate) async fn guard_admission(
    connection: &mut PgConnection,
    claim: &JobClaim,
    request: &OperationRequest,
    digest: &[u8],
) -> Result<(), OperationError> {
    let allowed:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM openmis_control.job WHERE id=$1 AND epoch=$2 AND owner=$3 AND attempt=$4 AND state='running' AND lease_until>clock_timestamp() AND operation_id IS NULL AND principal=$5 AND idempotency_key=$6 AND request_digest=$7)")
        .bind(claim.id()).bind(claim.epoch()).bind(&claim.owner).bind(claim.attempt()).bind(&request.principal).bind(&request.idempotency_key).bind(digest).fetch_one(connection).await.map_err(|_|OperationError::Unavailable)?;
    if allowed {
        Ok(())
    } else {
        Err(OperationError::StaleOwner)
    }
}
/// Native effects and final publication require a live claim when the operation
/// belongs to a job. Completed receipts remain available without a worker lease.
pub(crate) async fn guard_operation(
    connection: &mut PgConnection,
    id: &str,
    epoch: i64,
) -> Result<(), OperationError> {
    let invalid:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM openmis_control.job j JOIN openmis_control.operation o ON o.id=j.operation_id WHERE j.operation_id=$1 AND o.state NOT IN ('completed','failed','cancelled') AND NOT coalesce((j.epoch=$2 AND j.owner IS NOT NULL AND j.lease_until>clock_timestamp() AND j.state IN ('running','recovering')),false))")
        .bind(id).bind(epoch).fetch_one(connection).await.map_err(|_|OperationError::Unavailable)?;
    if invalid {
        return Err(OperationError::StaleOwner);
    }
    Ok(())
}
pub(crate) async fn attach(
    connection: &mut PgConnection,
    claim: &JobClaim,
    id: &str,
) -> Result<(), OperationError> {
    let changed=sqlx::query("UPDATE openmis_control.job j SET operation_id=o.id,progress=greatest(j.progress,1000),revision=j.revision+1,updated_at=clock_timestamp() FROM openmis_control.operation o WHERE j.id=$1 AND j.epoch=$2 AND j.owner=$3 AND j.attempt=$4 AND j.state='running' AND j.lease_until>clock_timestamp() AND (j.operation_id IS NULL OR j.operation_id=o.id) AND o.id=$5 AND j.principal=o.principal AND j.idempotency_key=o.idempotency_key AND j.request_digest=o.request_digest AND j.epoch=o.owner_epoch")
        .bind(claim.id()).bind(claim.epoch()).bind(&claim.owner).bind(claim.attempt()).bind(id).execute(connection).await.map_err(|_|OperationError::Unavailable)?;
    if changed.rows_affected() != 1 {
        return Err(OperationError::StaleOwner);
    }
    Ok(())
}
pub(crate) async fn attach_replay(
    store: &ControlStore,
    claim: &JobClaim,
    id: &str,
) -> Result<(), OperationError> {
    let mut tx = store
        .pool
        .begin()
        .await
        .map_err(|_| OperationError::Unavailable)?;
    crate::operation::owner(&mut tx, claim.epoch(), true).await?;
    attach(&mut tx, claim, id).await?;
    tx.commit().await.map_err(|_| OperationError::Unavailable)
}
