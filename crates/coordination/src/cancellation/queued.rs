use super::*;
use sqlx::Row;
impl ControlStore {
    /// Cancel durable dispatch before native admission. This takes the original
    /// request-key lock used by admission, so it cannot race into business writes.
    pub async fn request_queued_cancellation(
        &self,
        request: CancellationRequest,
        limits: OperationLimits,
    ) -> Result<Admission, CancellationError> {
        if request.expected_revision < 1 {
            return Err(CancellationError::Invalid);
        }
        let intent = OperationRequest {
            principal: request.principal.clone(),
            idempotency_key: request.idempotency_key,
            identity: RequestIdentity {
                operation_id: "cancel_operation".into(),
                target: request.target.clone(),
                payload: request
                    .reason
                    .map_or_else(|| json!({}), |r| json!({"reason":r})),
                preconditions: BTreeMap::from([(
                    "if-match".into(),
                    format!("\"q:{}\"", request.expected_revision),
                )]),
            },
        };
        let (body, digest) = operation::encode(&intent)?;
        if !(1..=1_000_000).contains(&limits.max_pending)
            || !(1..=2_147_483_648).contains(&limits.max_request_bytes)
        {
            return Err(CancellationError::Invalid);
        }
        if body.len() > limits.max_request_bytes as usize {
            return Err(CancellationError::Capacity);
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
        let original_key:Option<(String,String)>=sqlx::query_as("SELECT principal,idempotency_key FROM openmis_control.job WHERE id=$1 AND (principal=$2 OR $3)").bind(&request.target).bind(&request.principal).bind(request.administrator).fetch_optional(&mut *tx).await.map_err(|_|CancellationError::Unavailable)?;
        let original_key = serde_json::to_string(&original_key.ok_or(CancellationError::NotFound)?)
            .map_err(|_| CancellationError::Invalid)?;
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1,0))")
            .bind(original_key)
            .execute(&mut *tx)
            .await
            .map_err(|_| CancellationError::Unavailable)?;
        let row=sqlx::query("SELECT operation_id,revision,state,epoch,visibility_targets FROM openmis_control.job WHERE id=$1 AND (principal=$2 OR $3) FOR UPDATE").bind(&request.target).bind(&request.principal).bind(request.administrator).fetch_optional(&mut *tx).await.map_err(|_|CancellationError::Unavailable)?.ok_or(CancellationError::NotFound)?;
        if let Some(id) = row.get::<Option<String>, _>("operation_id") {
            let decided:bool=sqlx::query_scalar("SELECT decision IS NOT NULL OR state IN ('completed','failed','cancelled') FROM openmis_control.operation WHERE id=$1").bind(id).fetch_one(&mut *tx).await.map_err(|_|CancellationError::Unavailable)?;
            return Err(if decided {
                CancellationError::TooLate
            } else {
                CancellationError::Precondition
            });
        }
        if row.get::<&str, _>("state") == "rejected" {
            return Err(CancellationError::TooLate);
        }
        if row.get::<i64, _>("revision") != request.expected_revision {
            return Err(CancellationError::Precondition);
        }
        let epoch: i64 = row.get("epoch");
        let targets: serde_json::Value = row.get("visibility_targets");
        sqlx::query("UPDATE openmis_control.job SET state='rejected',error_code='cancelled',request_body=NULL,lease_until=NULL,progress=10000,revision=revision+1,updated_at=clock_timestamp() WHERE id=$1").bind(&request.target).execute(&mut *tx).await.map_err(|_|CancellationError::Unavailable)?;
        let result=json!({"kind":"operation_status","value":{"operation_id":request.target,"state":"cancelled"}}).to_string();
        let identity = json!({"kind":"operation_status","id":request.target});
        let id:String=sqlx::query_scalar("INSERT INTO openmis_control.operation(id,installation_id,principal,idempotency_key,request_digest,request_body,operation_id,target,allocated_ids,targets,owner_epoch,state,participants_declared) SELECT gen_random_uuid()::text,id,$1,$2,$3,$4,'cancel_operation',$5,'[]',$6,$7,'accepted',true FROM openmis_control.installation WHERE singleton RETURNING id")
            .bind(&intent.principal).bind(&intent.idempotency_key).bind(digest).bind(body).bind(&request.target).bind(targets).bind(epoch).fetch_one(&mut *tx).await.map_err(|_|CancellationError::Unavailable)?;
        sqlx::query("INSERT INTO openmis_control.decision(operation_id,outcome,fencing_epoch,result_digest,result_identity) VALUES($1,'commit',$2,$3,$4)").bind(&id).bind(epoch).bind(Sha256::digest(result.as_bytes()).to_vec()).bind(&identity).execute(&mut *tx).await.map_err(|_|CancellationError::Unavailable)?;
        sqlx::query("UPDATE openmis_control.operation SET state='completed',decision='commit',result_body=$2,result_identity=$3,completed_at=clock_timestamp(),updated_at=clock_timestamp(),revision=revision+1 WHERE id=$1").bind(&id).bind(result).bind(identity).execute(&mut *tx).await.map_err(|_|CancellationError::Unavailable)?;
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
