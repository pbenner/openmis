//! Stop registration is atomic with its receipt; native ABORT publication remains
//! a separate operation. No function in this module deletes filesystem objects.
use super::*;
use crate::{
    management::ManagementResult,
    operation::{Admission, OperationRequest, Outcome},
};
use openmis_domain::transfer::Event;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopError {
    Transfer(Error),
    TooLate,
}
impl From<Error> for StopError {
    fn from(e: Error) -> Self {
        Self::Transfer(e)
    }
}
impl std::fmt::Display for StopError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Transfer stop: {self:?}")
    }
}
impl std::error::Error for StopError {}
#[derive(Clone, Copy)]
pub struct StopLimits {
    pub max_request_bytes: u32,
    pub max_result_bytes: u32,
}
#[derive(Debug, Clone)]
pub struct ExpiryCursor {
    expires_at: i64,
    id: String,
}
pub struct ExpiryCandidate {
    pub principal: String,
    pub id: String,
}
pub struct ExpiryPage {
    pub candidates: Vec<ExpiryCandidate>,
    pub next: Option<ExpiryCursor>,
}
fn operation_error(e: operation::OperationError) -> StopError {
    StopError::Transfer(match e {
        operation::OperationError::Conflict => Error::Conflict,
        operation::OperationError::Invalid => Error::Invalid,
        operation::OperationError::StaleOwner => Error::StaleOwner,
        _ => Error::Unavailable,
    })
}
impl ControlStore {
    /// Internal keyset page. A decided publication cannot indefinitely starve
    /// later expired uploads; it remains pending for decision recovery.
    pub async fn expired_transfers(
        &self,
        now: i64,
        after: Option<ExpiryCursor>,
        limit: usize,
    ) -> Result<ExpiryPage, Error> {
        if now < 0 || !(1..=256).contains(&limit) {
            return Err(Error::Invalid);
        }
        let (expires, id) = after.map_or((-1, String::new()), |c| (c.expires_at, c.id));
        let mut rows = sqlx::query("SELECT id,principal,expires_at FROM openmis_control.transfer WHERE installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) AND state IN ('created','uploading','staged','publishing') AND expires_at<=$1 AND (expires_at,id)>($2,$3) ORDER BY expires_at,id LIMIT $4")
            .bind(now).bind(expires).bind(id).bind((limit+1) as i64).fetch_all(&self.pool).await.map_err(fail)?;
        let more = rows.len() > limit;
        rows.truncate(limit);
        let next = if more {
            rows.last().map(|r| ExpiryCursor {
                expires_at: r.get("expires_at"),
                id: r.get("id"),
            })
        } else {
            None
        };
        Ok(ExpiryPage {
            candidates: rows
                .into_iter()
                .map(|r| ExpiryCandidate {
                    principal: r.get("principal"),
                    id: r.get("id"),
                })
                .collect(),
            next,
        })
    }
    /// Canonical current visibility must be checked by the service on every
    /// request, including replay. The callback only renders the retained result.
    pub async fn cancel_transfer<F>(
        &self,
        request: OperationRequest,
        epoch: i64,
        now: i64,
        limits: StopLimits,
        represent: F,
    ) -> Result<Admission, StopError>
    where
        F: FnOnce(&Transfer, Option<&BTreeMap<String, String>>) -> Result<ManagementResult, Error>,
    {
        if request.identity.operation_id != "cancel_transfer"
            || request.identity.payload != serde_json::json!({})
            || !(1..=65536).contains(&limits.max_request_bytes)
            || !(1..=67_108_864).contains(&limits.max_result_bytes)
        {
            return Err(Error::Invalid.into());
        }
        let id = request
            .identity
            .target
            .strip_prefix("transfer:")
            .ok_or(Error::Invalid)?;
        let (body, digest) = operation::encode(&request).map_err(operation_error)?;
        if body.len() > limits.max_request_bytes as usize {
            return Err(Error::Capacity.into());
        }
        let mut tx = self.pool.begin().await.map_err(fail)?;
        sqlx::query("SET LOCAL lock_timeout='5s'")
            .execute(&mut *tx)
            .await
            .map_err(fail)?;
        let key = serde_json::to_string(&(&request.principal, &request.idempotency_key))
            .map_err(|_| Error::Invalid)?;
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1,0))")
            .bind(key)
            .execute(&mut *tx)
            .await
            .map_err(fail)?;
        if let Some(operation) = operation::lookup(&mut tx, &request, &digest)
            .await
            .map_err(operation_error)?
        {
            return Ok(Admission {
                operation,
                replayed: true,
            });
        }
        let reserved:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM openmis_control.job WHERE principal=$1 AND idempotency_key=$2)").bind(&request.principal).bind(&request.idempotency_key).fetch_one(&mut *tx).await.map_err(fail)?;
        if reserved {
            return Err(Error::Conflict.into());
        }
        let (transfer, original) = lock(&mut tx, &request.principal, id, epoch).await?;
        if original.as_ref().is_some_and(|o| o.decision.is_some()) || transfer.state.terminal() {
            return Err(StopError::TooLate);
        }
        if request.identity.preconditions
            != BTreeMap::from([(
                "if-match".into(),
                format!("\"{}\"", transfer.manifest_revision),
            )])
        {
            return Err(Error::Precondition.into());
        }
        let receipt_id: String = sqlx::query_scalar("SELECT gen_random_uuid()::text")
            .fetch_one(&mut *tx)
            .await
            .map_err(fail)?;
        stop(
            &mut tx,
            &transfer,
            original.as_ref(),
            false,
            Some(&receipt_id),
            now,
        )
        .await?;
        let transfer = reads::locked(&mut tx, &request.principal, id).await?;
        let checksums: Option<Value> = sqlx::query_scalar(
            "SELECT checksums FROM openmis_control.transfer_verification WHERE transfer_id=$1",
        )
        .bind(id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(fail)?;
        let checksums: Option<BTreeMap<String, String>> = checksums
            .map(serde_json::from_value)
            .transpose()
            .map_err(|_| Error::Unavailable)?;
        let result = represent(&transfer, checksums.as_ref())?;
        let value: Value = serde_json::from_str(&result.body).map_err(|_| Error::Invalid)?;
        if result.body.len() > limits.max_result_bytes as usize
            || result.identity != serde_json::json!({"kind":"transfer","id":id})
            || value["kind"] != "transfer"
            || value["value"]["id"] != id
            || value["value"]["state"]
                != serde_json::to_value(transfer.state).map_err(|_| Error::Invalid)?
            || value["value"]["published_resources"] != serde_json::json!([])
        {
            return Err(Error::Invalid.into());
        }
        sqlx::query("INSERT INTO openmis_control.operation(id,installation_id,principal,idempotency_key,request_digest,request_body,operation_id,target,allocated_ids,targets,owner_epoch,state,participants_declared) SELECT $1,id,$2,$3,$4,$5,'cancel_transfer',$6,'[]',$7,$8,'accepted',true FROM openmis_control.installation WHERE singleton")
            .bind(&receipt_id).bind(&request.principal).bind(&request.idempotency_key).bind(digest).bind(body).bind(&request.identity.target).bind(serde_json::json!([request.identity.target])).bind(epoch).execute(&mut *tx).await.map_err(fail)?;
        use sha2::{Digest, Sha256};
        sqlx::query("INSERT INTO openmis_control.decision(operation_id,outcome,fencing_epoch,result_digest,result_identity) VALUES($1,'commit',$2,$3,$4)").bind(&receipt_id).bind(epoch).bind(Sha256::digest(result.body.as_bytes()).to_vec()).bind(&result.identity).execute(&mut *tx).await.map_err(fail)?;
        sqlx::query("UPDATE openmis_control.operation SET state='completed',decision='commit',result_body=$2,result_identity=$3,completed_at=clock_timestamp(),updated_at=clock_timestamp(),revision=revision+1 WHERE id=$1").bind(&receipt_id).bind(result.body).bind(result.identity).execute(&mut *tx).await.map_err(fail)?;
        let operation = operation::load(&mut tx, &receipt_id)
            .await
            .map_err(operation_error)?
            .ok_or(Error::Unavailable)?;
        tx.commit().await.map_err(fail)?;
        Ok(Admission {
            operation,
            replayed: false,
        })
    }
    /// Internal bounded expiry sweep. A decided publication is never expired.
    pub async fn expire_transfer(
        &self,
        actor: &str,
        id: &str,
        epoch: i64,
        now: i64,
    ) -> Result<Transfer, StopError> {
        let mut tx = self.pool.begin().await.map_err(fail)?;
        let (transfer, original) = lock(&mut tx, actor, id, epoch).await?;
        if transfer.state == State::Expired {
            return Ok(transfer);
        }
        if transfer.state.terminal() || original.as_ref().is_some_and(|o| o.decision.is_some()) {
            return Err(StopError::TooLate);
        }
        stop(&mut tx, &transfer, original.as_ref(), true, None, now).await?;
        let transfer = reads::locked(&mut tx, actor, id).await?;
        tx.commit().await.map_err(fail)?;
        Ok(transfer)
    }
}
async fn lock(
    c: &mut PgConnection,
    actor: &str,
    id: &str,
    epoch: i64,
) -> Result<(Transfer, Option<operation::OperationRecord>), StopError> {
    let original:Option<Option<String>>=sqlx::query_scalar("SELECT operation_id FROM openmis_control.transfer WHERE principal=$1 AND id=$2 AND installation_id=(SELECT id FROM openmis_control.installation WHERE singleton)").bind(actor).bind(id).fetch_optional(&mut *c).await.map_err(fail)?;
    let original = original.ok_or(Error::NotFound)?;
    // Match decision/publication lock ordering: operation, installation, transfer.
    if let Some(id) = &original {
        sqlx::query("SELECT id FROM openmis_control.operation WHERE id=$1 FOR UPDATE")
            .bind(id)
            .fetch_one(&mut *c)
            .await
            .map_err(fail)?;
    }
    operation::resolution_owner(c, epoch, true)
        .await
        .map_err(operation_error)?;
    let transfer = reads::locked(c, actor, id).await?;
    if transfer.operation_id != original {
        return Err(Error::Conflict.into());
    }
    let operation = if let Some(id) = original {
        Some(
            operation::load(c, &id)
                .await
                .map_err(operation_error)?
                .ok_or(Error::Unavailable)?,
        )
    } else {
        None
    };
    Ok((transfer, operation))
}
async fn stop(
    c: &mut PgConnection,
    t: &Transfer,
    op: Option<&operation::OperationRecord>,
    expire: bool,
    receipt: Option<&str>,
    now: i64,
) -> Result<(), StopError> {
    if now < t.created_at || (expire && now < t.expires_at) {
        return Err(Error::Precondition.into());
    }
    let old: Option<String> = sqlx::query_scalar(
        "SELECT reason FROM openmis_control.transfer_stop_intent WHERE transfer_id=$1",
    )
    .bind(&t.id)
    .fetch_optional(&mut *c)
    .await
    .map_err(fail)?;
    if let Some(reason) = old {
        return if expire && reason == "expire" {
            Ok(())
        } else {
            Err(Error::Conflict.into())
        };
    }
    if let Some(op) = op
        && (op.decision.is_some() || op.state.terminal())
    {
        return Err(StopError::TooLate);
    }
    sqlx::query("INSERT INTO openmis_control.transfer_stop_intent(transfer_id,reason,receipt_operation_id,publication_operation_id,requested_at) VALUES($1,$2,$3,$4,$5)").bind(&t.id).bind(if expire{"expire"}else{"cancel"}).bind(receipt).bind(&t.operation_id).bind(now).execute(&mut *c).await.map_err(fail)?;
    if let Some(op) = op {
        if t.state != State::Publishing {
            return Err(Error::Precondition.into());
        }
        sqlx::query("UPDATE openmis_control.operation SET cancel_requested=true,revision=revision+1,updated_at=clock_timestamp() WHERE id=$1 AND NOT cancel_requested").bind(&op.id).execute(c).await.map_err(fail)?;
    } else {
        progress::transition(c, t, if expire { Event::Expire } else { Event::Cancel }).await?;
    }
    Ok(())
}
pub(super) async fn aborted_event(
    c: &mut PgConnection,
    t: &Transfer,
    op: &operation::OperationRecord,
) -> Result<Event, Error> {
    let reason:Option<String>=sqlx::query_scalar("SELECT reason FROM openmis_control.transfer_stop_intent WHERE transfer_id=$1 AND publication_operation_id=$2").bind(&t.id).bind(&op.id).fetch_optional(c).await.map_err(fail)?;
    if reason.is_some() && (!op.cancel_requested || op.decision != Some(Outcome::Abort)) {
        return Err(Error::Precondition);
    }
    Ok(match reason.as_deref() {
        Some("cancel") => Event::PublicationCancelled,
        Some("expire") => Event::PublicationExpired,
        None => Event::PublicationAborted,
        _ => return Err(Error::Unavailable),
    })
}
