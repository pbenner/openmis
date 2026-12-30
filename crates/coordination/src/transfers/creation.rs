use super::*;
use crate::{
    management::ManagementResult,
    operation::{Admission, OperationRequest},
};

pub(super) async fn create_in(
    c: &mut PgConnection,
    request: Create<'_>,
) -> Result<Transfer, Error> {
    let Create {
        principal,
        key,
        identity,
        manifest,
        owner,
        resource,
        now,
        lifetime_seconds,
        epoch,
        max_pending,
    } = request;
    for s in [principal, key, &owner.id, resource] {
        identifier(s)?;
    }
    if !(16..=256).contains(&key.len())
        || !matches!(owner.kind.as_str(), "objects" | "collections")
        || !(1..=604800).contains(&lifetime_seconds)
        || !(1..=100_000).contains(&max_pending)
        || now < 0
        || !identity.is_object()
        || !json_valid(identity)
    {
        return Err(Error::Invalid);
    }
    let expires = now.checked_add(lifetime_seconds).ok_or(Error::Invalid)?;
    let document = serde_json::to_value(manifest).map_err(|_| Error::Invalid)?;
    if identity.to_string().len() > 8_388_608 || document.to_string().len() > 8_388_608 {
        return Err(Error::Capacity);
    }
    // Serialize admission/quota with handover, without holding this lock while
    // receiving a body or touching the filesystem.
    generation(&mut *c, epoch).await?;
    if let Some(record) = reads::by_key(&mut *c, principal, key).await? {
        if record.identity != *identity {
            return Err(Error::Conflict);
        }
        return Ok(record);
    }
    let pending: i64 = sqlx::query_scalar("SELECT count(*) FROM openmis_control.transfer WHERE installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) AND state IN ('created','uploading','staged','publishing')").fetch_one(&mut *c).await.map_err(fail)?;
    if pending >= max_pending {
        return Err(Error::Capacity);
    }
    let row=sqlx::query("INSERT INTO openmis_control.transfer(installation_id,principal,idempotency_key,identity,manifest,owner,resource,created_at,expires_at) SELECT id,$1,$2,$3,$4,$5,$6,$7,$8 FROM openmis_control.installation WHERE singleton RETURNING *")
            .bind(principal).bind(key).bind(identity).bind(document).bind(serde_json::to_value(owner).map_err(|_| Error::Invalid)?).bind(resource).bind(now).bind(expires).fetch_one(&mut *c).await.map_err(fail)?;
    let record = reads::decode(&row)?;
    Ok(record)
}

fn operation_error(e: operation::OperationError) -> Error {
    match e {
        operation::OperationError::Conflict => Error::Conflict,
        operation::OperationError::Invalid => Error::Invalid,
        operation::OperationError::Capacity => Error::Capacity,
        operation::OperationError::StaleOwner => Error::StaleOwner,
        _ => Error::Unavailable,
    }
}
impl ControlStore {
    pub async fn create_transfer(&self, request: Create<'_>) -> Result<Transfer, Error> {
        let mut tx = self.pool.begin().await.map_err(fail)?;
        let record = create_in(&mut tx, request).await?;
        tx.commit().await.map_err(fail)?;
        Ok(record)
    }
    /// A reservation, its decision, and its typed receipt share one transaction.
    /// The caller checks current canonical access before every initial/replayed call.
    pub async fn create_transfer_operation<F>(
        &self,
        request: OperationRequest,
        create: Create<'_>,
        represent: F,
    ) -> Result<Admission, Error>
    where
        F: FnOnce(&Transfer) -> Result<ManagementResult, Error>,
    {
        if request.identity.operation_id != "create_transfer"
            || request.identity.target != "transfers"
            || !request.identity.preconditions.is_empty()
            || request.identity.payload != *create.identity
            || request.principal != create.principal
            || request.idempotency_key != create.key
        {
            return Err(Error::Invalid);
        }
        let (body, digest) = operation::encode(&request).map_err(operation_error)?;
        if body.len() > 8_388_608 {
            return Err(Error::Capacity);
        }
        let epoch = create.epoch;
        let mut tx = self.pool.begin().await.map_err(fail)?;
        sqlx::query("SET LOCAL lock_timeout='5s'")
            .execute(&mut *tx)
            .await
            .map_err(fail)?;
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1,0))")
            .bind(
                serde_json::to_string(&(&request.principal, &request.idempotency_key))
                    .map_err(|_| Error::Invalid)?,
            )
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
        let reserved: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM openmis_control.job WHERE principal=$1 AND idempotency_key=$2)")
            .bind(&request.principal).bind(&request.idempotency_key).fetch_one(&mut *tx).await.map_err(fail)?;
        if reserved {
            return Err(Error::Conflict);
        }
        let transfer = create_in(&mut tx, create).await?;
        let result = represent(&transfer)?;
        let value: Value = serde_json::from_str(&result.body).map_err(|_| Error::Invalid)?;
        if result.body.len() > 16_777_216 {
            return Err(Error::Capacity);
        }
        if transfer.state != State::Created
            || result.identity != serde_json::json!({"kind":"transfer","id":transfer.id})
            || value["kind"] != "transfer"
            || value["value"]["id"] != transfer.id
            || value["value"]["revision"] != transfer.manifest_revision
            || value["value"]["state"] != "created"
            || value["value"]["published_resources"] != serde_json::json!([])
        {
            return Err(Error::Invalid);
        }
        let id: String = sqlx::query("INSERT INTO openmis_control.operation(id,installation_id,principal,idempotency_key,request_digest,request_body,operation_id,target,allocated_ids,targets,owner_epoch,state,participants_declared) SELECT gen_random_uuid()::text,id,$1,$2,$3,$4,'create_transfer','transfers','[]',$5,$6,'accepted',true FROM openmis_control.installation WHERE singleton RETURNING id")
            .bind(&request.principal).bind(&request.idempotency_key).bind(digest).bind(body)
            .bind(serde_json::json!([format!("transfer:{}", transfer.id)])).bind(epoch)
            .fetch_one(&mut *tx).await.map_err(fail)?.get("id");
        use sha2::{Digest, Sha256};
        sqlx::query("INSERT INTO openmis_control.decision(operation_id,outcome,fencing_epoch,result_digest,result_identity) VALUES($1,'commit',$2,$3,$4)")
            .bind(&id).bind(epoch).bind(Sha256::digest(result.body.as_bytes()).to_vec()).bind(&result.identity).execute(&mut *tx).await.map_err(fail)?;
        sqlx::query("UPDATE openmis_control.operation SET state='completed',decision='commit',result_body=$2,result_identity=$3,completed_at=clock_timestamp(),updated_at=clock_timestamp(),revision=revision+1 WHERE id=$1")
            .bind(&id).bind(result.body).bind(result.identity).execute(&mut *tx).await.map_err(fail)?;
        let operation = operation::load(&mut tx, &id)
            .await
            .map_err(operation_error)?
            .ok_or(Error::Unavailable)?;
        tx.commit().await.map_err(fail)?;
        Ok(Admission {
            operation,
            replayed: false,
        })
    }
}
