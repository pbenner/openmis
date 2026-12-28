//! A cancellation receipt confirms durable registration, not native rollback.
//! The original operation stays pending until verified ABORT publication.
use crate::{
    control::ControlStore,
    operation::{
        self, Admission, OperationError, OperationLimits, OperationRequest, RequestIdentity,
    },
};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
mod queued;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CancellationError {
    Invalid,
    Unavailable,
    Conflict,
    NotFound,
    Precondition,
    TooLate,
    Capacity,
}
impl From<OperationError> for CancellationError {
    fn from(error: OperationError) -> Self {
        match error {
            OperationError::Conflict => Self::Conflict,
            OperationError::Invalid => Self::Invalid,
            _ => Self::Unavailable,
        }
    }
}
#[derive(Clone)]
pub struct CancellationRequest {
    pub principal: String,
    /// Supplied only by the service's current native authorization check.
    pub administrator: bool,
    pub target: String,
    pub expected_revision: i64,
    pub idempotency_key: String,
    pub reason: Option<String>,
}
impl ControlStore {
    /// Callers must also verify current visibility of every original target. The
    /// target lock is shared with the immutable decision writer. This control-only
    /// action needs no native write credentials and is available during recovery.
    pub async fn request_cancellation(
        &self,
        request: CancellationRequest,
        limits: OperationLimits,
    ) -> Result<Admission, CancellationError> {
        let payload = request
            .reason
            .as_ref()
            .map_or_else(|| json!({}), |reason| json!({"reason":reason}));
        let intent = OperationRequest {
            principal: request.principal.clone(),
            idempotency_key: request.idempotency_key,
            identity: RequestIdentity {
                operation_id: "cancel_operation".into(),
                target: request.target.clone(),
                payload,
                preconditions: BTreeMap::from([(
                    "if-match".into(),
                    format!("\"{}\"", request.expected_revision),
                )]),
            },
        };
        let (body, digest) = operation::encode(&intent)?;
        if request.expected_revision < 1
            || !(1..=1_000_000).contains(&limits.max_pending)
            || !(1..=2_147_483_648).contains(&limits.max_request_bytes)
        {
            return Err(CancellationError::Invalid);
        }
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|_| CancellationError::Unavailable)?;
        let key = serde_json::to_string(&(&intent.principal, &intent.idempotency_key))
            .map_err(|_| CancellationError::Invalid)?;
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1,0))")
            .bind(key)
            .execute(&mut *tx)
            .await
            .map_err(|_| CancellationError::Unavailable)?;
        if let Some(operation) = operation::lookup(&mut tx, &intent, &digest).await? {
            return Ok(Admission {
                operation,
                replayed: true,
            });
        }
        let reserved:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM openmis_control.job WHERE principal=$1 AND idempotency_key=$2)").bind(&intent.principal).bind(&intent.idempotency_key).fetch_one(&mut *tx).await.map_err(|_|CancellationError::Unavailable)?;
        if reserved {
            return Err(CancellationError::Conflict);
        }
        if body.len() > limits.max_request_bytes as usize {
            return Err(CancellationError::Capacity);
        }
        let locked:Option<String>=sqlx::query_scalar("SELECT id FROM openmis_control.operation WHERE id=$1 AND (principal=$2 OR $3) FOR UPDATE").bind(&request.target).bind(&request.principal).bind(request.administrator).fetch_optional(&mut *tx).await.map_err(|_|CancellationError::Unavailable)?;
        if locked.is_none() {
            return Err(CancellationError::NotFound);
        }
        let original = operation::load(&mut tx, &request.target)
            .await?
            .ok_or(CancellationError::NotFound)?;
        // Decision beats a stale revision so an irreversible outcome is explicit.
        if original.decision.is_some() || original.state.terminal() {
            return Err(CancellationError::TooLate);
        }
        if original.revision != request.expected_revision {
            return Err(CancellationError::Precondition);
        }
        // A second new key cannot create unbounded receipts for the same intent.
        if original.cancel_requested {
            return Err(CancellationError::Conflict);
        }
        let result = json!({"kind":"operation_status","value":{"operation_id":original.id,"state":original.state}}).to_string();
        let result_identity = json!({"kind":"operation_status","id":original.id});
        let result_digest = Sha256::digest(result.as_bytes()).to_vec();
        sqlx::query("UPDATE openmis_control.operation SET cancel_requested=true,revision=revision+1,updated_at=clock_timestamp() WHERE id=$1").bind(&original.id).execute(&mut *tx).await.map_err(|_|CancellationError::Unavailable)?;
        let id:String=sqlx::query_scalar("INSERT INTO openmis_control.operation(id,installation_id,principal,idempotency_key,request_digest,request_body,operation_id,target,allocated_ids,targets,owner_epoch,state,participants_declared) SELECT gen_random_uuid()::text,installation_id,$2,$3,$4,$5,'cancel_operation',id,'[]'::jsonb,targets,owner_epoch,'accepted',true FROM openmis_control.operation WHERE id=$1 RETURNING id")
            .bind(&original.id).bind(&intent.principal).bind(&intent.idempotency_key).bind(digest).bind(body).fetch_one(&mut *tx).await.map_err(|_|CancellationError::Unavailable)?;
        // This transaction is the entire cancellation-registration effect. Its
        // receipt cannot imply success of the original multi-resource mutation.
        sqlx::query("INSERT INTO openmis_control.decision(operation_id,outcome,fencing_epoch,result_digest,result_identity) VALUES($1,'commit',$2,$3,$4)").bind(&id).bind(original.owner_epoch).bind(result_digest).bind(&result_identity).execute(&mut *tx).await.map_err(|_|CancellationError::Unavailable)?;
        sqlx::query("UPDATE openmis_control.operation SET state='completed',decision='commit',result_body=$2,result_identity=$3,completed_at=clock_timestamp(),updated_at=clock_timestamp(),revision=revision+1 WHERE id=$1")
            .bind(&id).bind(result).bind(result_identity).execute(&mut *tx).await.map_err(|_|CancellationError::Unavailable)?;
        let operation = operation::load(&mut tx, &id)
            .await?
            .ok_or(CancellationError::Unavailable)?;
        tx.commit()
            .await
            .map_err(|_| CancellationError::Unavailable)?;
        Ok(Admission {
            operation,
            replayed: false,
        })
    }
}
