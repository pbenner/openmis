use super::*;
use crate::jobs::{JobError, QueuedReceipt};
use serde_json::{Value, json};
pub enum PublicOperation {
    Native(Box<OperationRecord>),
    Queued(Box<QueuedReceipt>),
}
impl PublicOperation {
    pub fn id(&self) -> &str {
        match self {
            Self::Native(r) => &r.id,
            Self::Queued(r) => &r.job.id,
        }
    }
    pub fn state(&self) -> &str {
        match self {
            Self::Native(r) => r.state.as_str(),
            Self::Queued(r) => r.state(),
        }
    }
    pub fn revision(&self) -> String {
        match self {
            Self::Native(r) => r.revision.to_string(),
            Self::Queued(r) => r.revision(),
        }
    }
}
pub struct PublicOperationQuery {
    pub scope: OperationScope,
    pub state: Option<String>,
    pub limit: u32,
}
impl PublicOperationQuery {
    fn validate(&self) -> Result<(), OperationError> {
        if self.scope.principal.is_empty()
            || self.scope.principal.len() > 512
            || !(1..=200).contains(&self.limit)
            || self.state.as_ref().is_some_and(|s| {
                s != "queued" && serde_json::from_value::<OperationState>(json!(s)).is_err()
            })
        {
            Err(OperationError::Invalid)
        } else {
            Ok(())
        }
    }
    fn cursor_key(&self) -> Value {
        json!({"route":"operations","administrator":self.scope.administrator,"state":self.state,"limit":self.limit})
    }
}
fn failure(error: JobError) -> OperationError {
    match error {
        JobError::Invalid => OperationError::Invalid,
        JobError::Capacity => OperationError::Capacity,
        _ => OperationError::Unavailable,
    }
}
impl ControlStore {
    pub async fn inspect_public_operation(
        &self,
        scope: &OperationScope,
        id: &str,
        max_bytes: u32,
    ) -> Result<Option<PublicOperation>, OperationError> {
        if let Some(record) = self.inspect_operation(scope, id, max_bytes).await? {
            return Ok(Some(PublicOperation::Native(Box::new(record))));
        }
        let Some(queued) = self
            .inspect_queued_request(scope, id)
            .await
            .map_err(failure)?
        else {
            return Ok(None);
        };
        // Admission can finish between the two reads. Never return stale queued
        // status after observing its durable native-operation link.
        if let Some(id) = &queued.job.operation_id {
            return self
                .inspect_operation(scope, id, max_bytes)
                .await
                .map(|r| r.map(|r| PublicOperation::Native(Box::new(r))));
        }
        Ok(Some(PublicOperation::Queued(Box::new(queued))))
    }
    pub async fn public_operation_candidates(
        &self,
        query: &PublicOperationQuery,
        after: Option<&str>,
        batch: u32,
    ) -> Result<Vec<String>, OperationError> {
        query.validate()?;
        if !(1..=200).contains(&batch) {
            return Err(OperationError::Invalid);
        }
        sqlx::query_scalar("WITH receipts AS (SELECT id,principal,accepted_at,state FROM openmis_control.operation UNION ALL SELECT id,principal,created_at AS accepted_at,CASE WHEN state='rejected' THEN CASE WHEN error_code='cancelled' THEN 'cancelled' ELSE 'failed' END ELSE 'queued' END AS state FROM openmis_control.job WHERE operation_id IS NULL) SELECT id FROM receipts o WHERE (principal=$1 OR $2) AND ($3::text IS NULL OR state=$3) AND ($4::text IS NULL OR (accepted_at,id)>(SELECT accepted_at,id FROM receipts WHERE id=$4)) ORDER BY accepted_at,id LIMIT $5")
            .bind(&query.scope.principal).bind(query.scope.administrator).bind(&query.state).bind(after).bind(i64::from(batch)).fetch_all(&self.pool).await.map_err(|_|OperationError::Unavailable)
    }
    pub async fn public_operation_cursor(
        &self,
        query: &PublicOperationQuery,
        after: &str,
    ) -> Result<String, OperationError> {
        query.validate()?;
        self.save_read_cursor(
            &query.scope.principal,
            &query.cursor_key(),
            &json!({"after":after}),
        )
        .await
    }
    pub async fn resolve_public_operation_cursor(
        &self,
        query: &PublicOperationQuery,
        token: &str,
    ) -> Result<String, OperationError> {
        query.validate()?;
        self.resolve_read_cursor(&query.scope.principal, &query.cursor_key(), token)
            .await?["after"]
            .as_str()
            .map(str::to_owned)
            .ok_or(OperationError::Unavailable)
    }
}
