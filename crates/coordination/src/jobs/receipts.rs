//! Principal-scoped dispatch status. A job receipt is deliberately distinct from
//! validated native intent and cannot serve as a decision or publication permit.
use super::*;
use crate::inspection::OperationScope;
#[derive(Debug)]
pub struct QueuedReceipt {
    pub job: JobRecord,
    pub principal: String,
    pub target: String,
    pub visibility_targets: Vec<String>,
    pub accepted_at: i64,
    pub updated_at: i64,
}
impl QueuedReceipt {
    pub fn state(&self) -> &'static str {
        if self.job.state == JobState::Rejected {
            if self.job.error_code.as_deref() == Some("cancelled") {
                "cancelled"
            } else {
                "failed"
            }
        } else {
            "queued"
        }
    }
    pub fn revision(&self) -> String {
        format!("q:{}", self.job.revision)
    }
}
impl ControlStore {
    pub async fn inspect_queued_request(
        &self,
        scope: &OperationScope,
        id: &str,
    ) -> Result<Option<QueuedReceipt>, JobError> {
        if scope.principal.is_empty()
            || scope.principal.len() > 512
            || id.is_empty()
            || id.len() > 512
        {
            return Err(JobError::Invalid);
        }
        // Only bounded identity/scope fields are fetched; request_body is private.
        let row=sqlx::query("SELECT id,kind,operation_id,state,epoch,attempt,progress,revision,error_code,principal,target,visibility_targets,floor(extract(epoch FROM created_at))::bigint AS accepted_seconds,floor(extract(epoch FROM updated_at))::bigint AS updated_seconds FROM openmis_control.job WHERE id=$1 AND (principal=$2 OR $3)").bind(id).bind(&scope.principal).bind(scope.administrator).fetch_optional(&self.pool).await.map_err(|_|JobError::Unavailable)?;
        row.map(|r| {
            Ok(QueuedReceipt {
                job: decode(&r)?,
                principal: r.get("principal"),
                target: r.get("target"),
                visibility_targets: serde_json::from_value(r.get("visibility_targets"))
                    .map_err(|_| JobError::Unavailable)?,
                accepted_at: r.get("accepted_seconds"),
                updated_at: r.get("updated_seconds"),
            })
        })
        .transpose()
    }
}
