//! Immutable workflow binding journal. Native validation belongs to the worker;
//! control guards bind that observation to a request and its published outcome.
mod guards;
use crate::{
    control::ControlStore,
    management::ManagementError,
    operation::{self, OperationRecord},
};
use openmis_domain::process::TypeRef;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::PgConnection;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BindingRole {
    Input,
    Output,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SubmissionContext {
    pub process_id: String,
    pub process_revision: String,
    pub node_id: String,
    pub binding_role: BindingRole,
    pub binding: TypeRef,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SubmissionIntent {
    pub context: SubmissionContext,
    pub observed_head_revision: String,
    pub entity_kind: String,
    pub entity_id: String,
    pub entity_revision: String,
}
fn unavailable(_: sqlx::Error) -> ManagementError {
    ManagementError::Unavailable
}
async fn intent_in(
    c: &mut PgConnection,
    id: &str,
) -> Result<Option<SubmissionIntent>, ManagementError> {
    let value: Option<Value> = sqlx::query_scalar(
        "SELECT document FROM openmis_control.process_submission_intent WHERE operation_id=$1",
    )
    .bind(id)
    .fetch_optional(c)
    .await
    .map_err(unavailable)?;
    value
        .map(|v| serde_json::from_value(v).map_err(|_| ManagementError::Unavailable))
        .transpose()
}
impl ControlStore {
    /// Private worker verification input; never expose this without record and
    /// operation visibility checks at an API boundary.
    pub async fn process_submission_intent(
        &self,
        id: &str,
    ) -> Result<Option<SubmissionIntent>, ManagementError> {
        let mut connection = self.pool.acquire().await.map_err(unavailable)?;
        intent_in(&mut connection, id).await
    }
    /// Called only after the worker validates the resulting native record under
    /// retained locks. This row alone never denotes a completed submission.
    pub async fn stage_process_submission(
        &self,
        id: &str,
        epoch: i64,
        intent: &SubmissionIntent,
    ) -> Result<(), ManagementError> {
        let value = serde_json::to_value(intent).map_err(|_| ManagementError::Invalid)?;
        if value.to_string().len() > 65536 {
            return Err(ManagementError::Capacity);
        }
        let mut tx = self.pool.begin().await.map_err(unavailable)?;
        crate::participant::lock_operation(&mut tx, id, epoch, false)
            .await
            .map_err(|_| ManagementError::Unavailable)?;
        let op = operation::load(&mut tx, id)
            .await
            .map_err(|_| ManagementError::Unavailable)?
            .ok_or(ManagementError::NotFound)?;
        if !op.coordinated || op.decision.is_some() || op.cancel_requested || op.state.terminal() {
            return Err(ManagementError::Precondition);
        }
        guards::request(&mut tx, &op, intent).await?;
        guards::process(&mut tx, intent).await?;
        sqlx::query("INSERT INTO openmis_control.process_submission_intent(operation_id,document) VALUES($1,$2) ON CONFLICT DO NOTHING").bind(id).bind(value).execute(&mut *tx).await.map_err(unavailable)?;
        if intent_in(&mut tx, id).await?.as_ref() != Some(intent) {
            return Err(ManagementError::Conflict);
        }
        tx.commit().await.map_err(unavailable)
    }
}
pub(crate) async fn check_commit_in(
    c: &mut PgConnection,
    op: &OperationRecord,
    body: Option<&str>,
    identity: Option<&Value>,
) -> Result<(), ManagementError> {
    let requested = guards::requested(c, op).await?;
    let intent = intent_in(c, &op.id).await?;
    match (requested, intent) {
        (None, None) => Ok(()),
        (Some(_), Some(intent)) => {
            guards::request(c, op, &intent).await?;
            guards::result(op, &intent, body, identity)?;
            guards::process(c, &intent).await
        }
        _ => Err(ManagementError::Invalid),
    }
}
pub(crate) async fn publish_in(
    c: &mut PgConnection,
    op: &OperationRecord,
    body: Option<&str>,
    identity: Option<&Value>,
) -> Result<(), ManagementError> {
    let Some(context) = guards::requested(c, op).await? else {
        return Ok(());
    };
    let intent = intent_in(c, &op.id)
        .await?
        .ok_or(ManagementError::Invalid)?;
    guards::request(c, op, &intent).await?;
    guards::result(op, &intent, body, identity)?;
    // Do not re-resolve the latest workflow or contact a review provider after
    // the immutable commit decision. The exact accepted snapshot is historical.
    let binding = serde_json::to_value(&context.binding).map_err(|_| ManagementError::Invalid)?;
    let role = match context.binding_role {
        BindingRole::Input => "input",
        BindingRole::Output => "output",
    };
    sqlx::query("INSERT INTO openmis_control.process_submission(operation_id,installation_id,process_id,process_revision,node_id,binding_role,binding,entity_kind,entity_id,entity_revision,actor_id,submitted_at) SELECT $1,i.id,$2,$3,$4,$5,$6,$7,$8,$9,$10,d.decided_at FROM openmis_control.installation i JOIN openmis_control.decision d ON d.operation_id=$1 AND d.outcome='commit' WHERE i.singleton")
        .bind(&op.id).bind(&context.process_id).bind(&context.process_revision).bind(&context.node_id).bind(role).bind(binding).bind(&intent.entity_kind).bind(&intent.entity_id).bind(&intent.entity_revision).bind(&op.principal).execute(c).await.map_err(unavailable)?;
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ValidationField {
    pub path: String,
    pub code: String,
    pub message: String,
}
impl ControlStore {
    pub async fn record_process_validation_fields(
        &self,
        id: &str,
        epoch: i64,
        fields: &[ValidationField],
    ) -> Result<(), ManagementError> {
        if fields.len() > 4096
            || fields.iter().any(|f| {
                !f.path.starts_with("/properties/")
                    || f.path.len() > 2048
                    || f.code != "required"
                    || f.message != "This field is required by the selected process."
            })
        {
            return Err(ManagementError::Invalid);
        }
        let value = serde_json::to_value(fields).map_err(|_| ManagementError::Invalid)?;
        if value.to_string().len() > 262144 {
            return Err(ManagementError::Capacity);
        }
        let mut tx = self.pool.begin().await.map_err(unavailable)?;
        crate::participant::lock_operation(&mut tx, id, epoch, false)
            .await
            .map_err(|_| ManagementError::Unavailable)?;
        let op = operation::load(&mut tx, id)
            .await
            .map_err(|_| ManagementError::Unavailable)?
            .ok_or(ManagementError::NotFound)?;
        if !op.coordinated
            || op.decision.is_some()
            || op.cancel_requested
            || op.state.terminal()
            || guards::requested(&mut tx, &op).await?.is_none()
        {
            return Err(ManagementError::Precondition);
        }
        sqlx::query("INSERT INTO openmis_control.operation_validation_error(operation_id,fields) VALUES($1,$2)").bind(id).bind(value).execute(&mut *tx).await.map_err(unavailable)?;
        tx.commit().await.map_err(unavailable)
    }
}
