use super::*;
use crate::operation;
impl JobQueue {
    pub async fn claim(
        &self,
        epoch: i64,
        owner: &str,
        kinds: &[String],
    ) -> Result<Option<JobClaim>, JobError> {
        self.claim_inner(epoch, owner, kinds, false).await
    }
    pub async fn claim_recovery(
        &self,
        epoch: i64,
        owner: &str,
        kinds: &[String],
    ) -> Result<Option<JobClaim>, JobError> {
        self.claim_inner(epoch, owner, kinds, true).await
    }
    async fn claim_inner(
        &self,
        epoch: i64,
        owner: &str,
        kinds: &[String],
        recovering: bool,
    ) -> Result<Option<JobClaim>, JobError> {
        if !token(owner) || kinds.len() > 256 || kinds.iter().any(|k| !token(k)) {
            return Err(JobError::Invalid);
        }
        if recovering {
            self.store
                .recovery_ownership(epoch)
                .await
                .map_err(|_| JobError::StaleClaim)?;
        }
        let mut tx = self
            .store
            .pool
            .begin()
            .await
            .map_err(|_| JobError::Unavailable)?;
        if recovering {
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
        } else {
            operation::owner(&mut tx, epoch, true).await?;
            if !crate::installation::live_worker(&mut tx, epoch)
                .await
                .map_err(|_| JobError::Unavailable)?
            {
                return Err(JobError::StaleClaim);
            }
        }
        let row=sqlx::query("SELECT * FROM openmis_control.job WHERE epoch=$1 AND state IN ('queued','recovering') AND state=$2 AND owner IS NULL AND kind=ANY($3) ORDER BY created_at,id LIMIT 1 FOR UPDATE SKIP LOCKED")
            .bind(epoch).bind(if recovering {"recovering"}else{"queued"}).bind(kinds).fetch_optional(&mut *tx).await.map_err(|_|JobError::Unavailable)?;
        let Some(row) = row else {
            return Ok(None);
        };
        let active:i64=sqlx::query_scalar("SELECT count(*) FROM openmis_control.job WHERE state IN ('running','recovering') AND owner IS NOT NULL").fetch_one(&mut *tx).await.map_err(|_|JobError::Unavailable)?;
        if active >= i64::from(self.limits.max_running) {
            return Err(JobError::Capacity);
        }
        let request = if recovering {
            None
        } else {
            Some(OperationRequest {
                principal: row.get("principal"),
                idempotency_key: row.get("idempotency_key"),
                identity: serde_json::from_str(&row.get::<String, _>("request_body"))
                    .map_err(|_| JobError::Unavailable)?,
            })
        };
        let id: String = row.get("id");
        sqlx::query("UPDATE openmis_control.job SET state=$2,owner=$3,attempt=attempt+1,lease_until=clock_timestamp()+make_interval(secs=>$4),progress=0,revision=revision+1,updated_at=clock_timestamp() WHERE id=$1")
            .bind(&id).bind(if recovering {"recovering"}else{"running"}).bind(owner).bind(f64::from(self.limits.lease_seconds)).execute(&mut *tx).await.map_err(|_|JobError::Unavailable)?;
        let record = load(&mut tx, &id).await?;
        tx.commit().await.map_err(|_| JobError::Unavailable)?;
        Ok(Some(JobClaim {
            record,
            owner: owner.into(),
            request,
        }))
    }
    pub async fn heartbeat(
        &self,
        claim: &JobClaim,
        progress: Option<u16>,
    ) -> Result<JobRecord, JobError> {
        if progress.is_some_and(|p| p > 10000) {
            return Err(JobError::Invalid);
        }
        let mut tx = self
            .store
            .pool
            .begin()
            .await
            .map_err(|_| JobError::Unavailable)?;
        let current = claim_guard(&mut tx, claim, false).await?;
        if progress.is_some_and(|p| p < current.progress) {
            return Err(JobError::Conflict);
        }
        sqlx::query("UPDATE openmis_control.job SET lease_until=clock_timestamp()+make_interval(secs=>$2),progress=coalesce($3,progress),revision=revision+1,updated_at=clock_timestamp() WHERE id=$1")
            .bind(claim.id()).bind(f64::from(self.limits.lease_seconds)).bind(progress.map(i32::from)).execute(&mut *tx).await.map_err(|_|JobError::Unavailable)?;
        let record = load(&mut tx, claim.id()).await?;
        tx.commit().await.map_err(|_| JobError::Unavailable)?;
        Ok(record)
    }
    pub async fn reject(&self, claim: &JobClaim, code: &str) -> Result<JobRecord, JobError> {
        if !error_code(code) {
            return Err(JobError::Invalid);
        }
        let mut tx = self
            .store
            .pool
            .begin()
            .await
            .map_err(|_| JobError::Unavailable)?;
        let record = claim_guard(&mut tx, claim, false).await?;
        if record.operation_id.is_some() {
            return Err(JobError::Conflict);
        }
        sqlx::query("UPDATE openmis_control.job SET state='rejected',error_code=$2,request_body=NULL,lease_until=NULL,revision=revision+1,updated_at=clock_timestamp() WHERE id=$1")
            .bind(claim.id()).bind(code).execute(&mut *tx).await.map_err(|_|JobError::Unavailable)?;
        let record = load(&mut tx, claim.id()).await?;
        tx.commit().await.map_err(|_| JobError::Unavailable)?;
        Ok(record)
    }
    pub async fn finish(&self, claim: &JobClaim) -> Result<JobRecord, JobError> {
        let completed=sqlx::query("SELECT * FROM openmis_control.job WHERE id=$1 AND epoch=$2 AND owner=$3 AND attempt=$4 AND state='completed'")
            .bind(claim.id()).bind(claim.epoch()).bind(&claim.owner).bind(claim.attempt()).fetch_optional(&self.store.pool).await.map_err(|_|JobError::Unavailable)?;
        if let Some(row) = completed {
            return decode(&row);
        }
        let mut tx = self
            .store
            .pool
            .begin()
            .await
            .map_err(|_| JobError::Unavailable)?;
        let record = claim_guard(&mut tx, claim, true).await?;
        if record.state == JobState::Completed {
            return Ok(record);
        }
        let operation = record.operation_id.ok_or(JobError::Conflict)?;
        let terminal:bool=sqlx::query_scalar("SELECT state IN ('completed','failed','cancelled') FROM openmis_control.operation WHERE id=$1").bind(operation).fetch_one(&mut *tx).await.map_err(|_|JobError::Unavailable)?;
        if !terminal {
            return Err(JobError::Conflict);
        }
        sqlx::query("UPDATE openmis_control.job SET state='completed',request_body=NULL,lease_until=NULL,progress=10000,revision=revision+1,updated_at=clock_timestamp() WHERE id=$1")
            .bind(claim.id()).execute(&mut *tx).await.map_err(|_|JobError::Unavailable)?;
        let record = load(&mut tx, claim.id()).await?;
        tx.commit().await.map_err(|_| JobError::Unavailable)?;
        Ok(record)
    }
}
async fn claim_guard(
    connection: &mut PgConnection,
    claim: &JobClaim,
    completed: bool,
) -> Result<JobRecord, JobError> {
    // Installation is locked before the job, matching admission/claim order.
    operation::resolution_owner(connection, claim.epoch(), true).await?;
    let row=sqlx::query("SELECT * FROM openmis_control.job WHERE id=$1 AND epoch=$2 AND owner=$3 AND attempt=$4 AND ((lease_until>clock_timestamp() AND state IN ('running','recovering')) OR ($5 AND state='completed')) FOR UPDATE")
        .bind(claim.id()).bind(claim.epoch()).bind(&claim.owner).bind(claim.attempt()).bind(completed).fetch_optional(connection).await.map_err(|_|JobError::Unavailable)?.ok_or(JobError::StaleClaim)?;
    decode(&row)
}
