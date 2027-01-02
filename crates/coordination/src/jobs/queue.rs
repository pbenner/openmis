use super::*;
use crate::operation;
impl JobQueue {
    /// Resolve immutable retry identity before touching current native targets.
    /// Services still authorize the returned receipt before exposing it.
    pub async fn lookup_request(
        &self,
        request: &OperationRequest,
    ) -> Result<Option<Submission>, JobError> {
        let (_, digest) = operation::encode(request)?;
        let mut c = self
            .store
            .pool
            .acquire()
            .await
            .map_err(|_| JobError::Unavailable)?;
        if let Some(record) = operation::lookup(&mut c, request, &digest).await? {
            return Ok(Some(Submission::ExistingOperation(Box::new(record))));
        }
        let row=sqlx::query("SELECT id,kind,operation_id,state,epoch,attempt,progress,revision,error_code,request_digest FROM openmis_control.job WHERE installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) AND principal=$1 AND idempotency_key=$2")
            .bind(&request.principal).bind(&request.idempotency_key).fetch_optional(&mut *c).await.map_err(|_|JobError::Unavailable)?;
        row.map(|row| {
            if row.get::<Vec<u8>, _>("request_digest") != digest {
                return Err(JobError::Conflict);
            }
            Ok(Submission::Job(decode(&row)?))
        })
        .transpose()
    }
    pub async fn new_worker_identity(&self) -> Result<String, JobError> {
        sqlx::query_scalar("SELECT gen_random_uuid()::text")
            .fetch_one(&self.store.pool)
            .await
            .map_err(|_| JobError::Unavailable)
    }
    /// Advisory status after dispatch interruption; it grants no new ownership
    /// and releases neither a lease nor any native/publication reservation.
    pub async fn interrupted(&self, claim: &JobClaim) -> Result<(), JobError> {
        let mut tx = self
            .store
            .pool
            .begin()
            .await
            .map_err(|_| JobError::Unavailable)?;
        let operation:Option<Option<String>>=sqlx::query_scalar("SELECT operation_id FROM openmis_control.job WHERE id=$1 AND epoch=$2 AND owner=$3 AND attempt=$4")
            .bind(claim.id()).bind(claim.epoch()).bind(&claim.owner).bind(claim.attempt()).fetch_optional(&mut *tx).await.map_err(|_|JobError::Unavailable)?;
        let Some(operation) = operation else {
            return Err(JobError::StaleClaim);
        };
        if let Some(id) = operation {
            let epoch: Option<i64> = sqlx::query_scalar(
                "SELECT owner_epoch FROM openmis_control.operation WHERE id=$1 FOR UPDATE",
            )
            .bind(&id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(|_| JobError::Unavailable)?;
            if epoch != Some(claim.epoch()) {
                return Err(JobError::StaleClaim);
            }
            operation::resolution_owner(&mut tx, claim.epoch(), true).await?;
            sqlx::query("UPDATE openmis_control.operation SET state='recovering',revision=revision+1,updated_at=clock_timestamp() WHERE id=$1 AND state NOT IN ('completed','failed','cancelled','recovering')").bind(id).execute(&mut *tx).await.map_err(|_|JobError::Unavailable)?;
        }
        tx.commit().await.map_err(|_| JobError::Unavailable)
    }
    pub async fn submit(&self, request: OperationRequest) -> Result<Submission, JobError> {
        self.submit_visible(request, Vec::new()).await
    }
    /// Targets are derived by the trusted service from typed intent, not supplied
    /// as permissions. Inspection must resolve their current native visibility.
    pub async fn submit_visible(
        &self,
        request: OperationRequest,
        mut visibility_targets: Vec<String>,
    ) -> Result<Submission, JobError> {
        visibility_targets.sort();
        visibility_targets.dedup();
        if visibility_targets.len() > 256
            || visibility_targets
                .iter()
                .any(|t| t.is_empty() || t.len() > 1024 || t.contains('\0'))
        {
            return Err(JobError::Invalid);
        }
        let (body, digest) = operation::encode(&request)?;
        let mut tx = self
            .store
            .pool
            .begin()
            .await
            .map_err(|_| JobError::Unavailable)?;
        let key = serde_json::to_string(&(&request.principal, &request.idempotency_key))
            .map_err(|_| JobError::Invalid)?;
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1,0))")
            .bind(key)
            .execute(&mut *tx)
            .await
            .map_err(|_| JobError::Unavailable)?;
        if let Some(record) = operation::lookup(&mut tx, &request, &digest).await? {
            return Ok(Submission::ExistingOperation(Box::new(record)));
        }
        let existing = sqlx::query(
            "SELECT * FROM openmis_control.job WHERE installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) AND principal=$1 AND idempotency_key=$2",
        )
        .bind(&request.principal)
        .bind(&request.idempotency_key)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|_| JobError::Unavailable)?;
        if let Some(row) = existing {
            if row.get::<Vec<u8>, _>("request_digest") != digest {
                return Err(JobError::Conflict);
            }
            return Ok(Submission::Job(decode(&row)?));
        }
        if body.len() > self.limits.max_request_bytes as usize {
            return Err(JobError::Capacity);
        }
        if !token(&request.identity.operation_id) {
            return Err(JobError::Invalid);
        }
        let epoch:Option<i64>=sqlx::query_scalar("SELECT epoch FROM openmis_control.installation WHERE singleton AND active_family='openmis' AND mode='enabled' AND admission_open AND epoch>0 FOR UPDATE")
            .fetch_optional(&mut *tx).await.map_err(|_|JobError::Unavailable)?;
        let epoch = epoch.ok_or(JobError::StaleClaim)?;
        operation::owner(&mut tx, epoch, false).await?;
        if !crate::installation::live_worker(&mut tx, epoch)
            .await
            .map_err(|_| JobError::Unavailable)?
        {
            return Err(JobError::StaleClaim);
        }
        let pending: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM openmis_control.job WHERE state IN ('queued','running','recovering')",
        )
        .fetch_one(&mut *tx)
        .await
        .map_err(|_| JobError::Unavailable)?;
        if pending >= i64::from(self.limits.max_pending) {
            return Err(JobError::Capacity);
        }
        let fits: bool = sqlx::query_scalar("SELECT octet_length($1::jsonb::text)<=262144")
            .bind(serde_json::json!(visibility_targets))
            .fetch_one(&mut *tx)
            .await
            .map_err(|_| JobError::Unavailable)?;
        if !fits {
            return Err(JobError::Invalid);
        }
        let row=sqlx::query("INSERT INTO openmis_control.job(id,installation_id,principal,idempotency_key,request_digest,request_body,kind,state,epoch,target,visibility_targets) SELECT gen_random_uuid()::text,id,$1,$2,$3,$4,$5,'queued',$6,$7,$8 FROM openmis_control.installation WHERE singleton RETURNING *")
            .bind(request.principal).bind(request.idempotency_key).bind(digest).bind(body).bind(request.identity.operation_id).bind(epoch).bind(request.identity.target).bind(serde_json::json!(visibility_targets)).fetch_one(&mut *tx).await.map_err(|_|JobError::Unavailable)?;
        let record = decode(&row)?;
        tx.commit().await.map_err(|_| JobError::Unavailable)?;
        Ok(Submission::Job(record))
    }
    pub async fn get_for(&self, principal: &str, id: &str) -> Result<Option<JobRecord>, JobError> {
        sqlx::query("SELECT * FROM openmis_control.job WHERE id=$1 AND principal=$2")
            .bind(id)
            .bind(principal)
            .fetch_optional(&self.store.pool)
            .await
            .map_err(|_| JobError::Unavailable)?
            .map(|r| decode(&r))
            .transpose()
    }
    /// No business work is reclaimed by this cleanup: immutable terminal operation
    /// receipts are already authoritative even if the worker lost its response.
    pub async fn reconcile_terminal(&self, limit: u32) -> Result<u64, JobError> {
        if !(1..=1024).contains(&limit) {
            return Err(JobError::Invalid);
        }
        let changed=sqlx::query("WITH ready AS (SELECT j.id FROM openmis_control.job j JOIN openmis_control.operation o ON o.id=j.operation_id WHERE j.state IN ('queued','running','recovering') AND o.state IN ('completed','failed','cancelled') ORDER BY j.created_at,j.id LIMIT $1 FOR UPDATE OF j SKIP LOCKED) UPDATE openmis_control.job j SET state='completed',request_body=NULL,lease_until=NULL,progress=10000,revision=revision+1,updated_at=clock_timestamp() FROM ready WHERE j.id=ready.id")
            .bind(i64::from(limit)).execute(&self.store.pool).await.map_err(|_|JobError::Unavailable)?;
        Ok(changed.rows_affected())
    }
    /// Restore claims only after the generation controller has physically excluded
    /// all old writers. Expiration itself is never an authorization to take over.
    pub async fn reclaim_fenced(&self, epoch: i64) -> Result<u64, JobError> {
        self.store
            .recovery_ownership(epoch)
            .await
            .map_err(|_| JobError::StaleClaim)?;
        let mut tx = self
            .store
            .pool
            .begin()
            .await
            .map_err(|_| JobError::Unavailable)?;
        operation::resolution_owner(&mut tx, epoch, true).await?;
        let blocked: bool = sqlx::query_scalar(
            "SELECT mode='blocked' FROM openmis_control.installation WHERE singleton",
        )
        .fetch_one(&mut *tx)
        .await
        .map_err(|_| JobError::Unavailable)?;
        if !blocked {
            return Err(JobError::StaleClaim);
        }
        let changed=sqlx::query("UPDATE openmis_control.job SET epoch=$1,owner=NULL,lease_until=NULL,state=CASE WHEN operation_id IS NULL THEN 'queued' ELSE 'recovering' END,revision=revision+1,updated_at=clock_timestamp() WHERE epoch<$1 AND state NOT IN ('completed','rejected')")
            .bind(epoch).execute(&mut *tx).await.map_err(|_|JobError::Unavailable)?;
        tx.commit().await.map_err(|_| JobError::Unavailable)?;
        Ok(changed.rows_affected())
    }
}
