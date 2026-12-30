//! Durable source-bound metadata intent and atomic provenance publication.
//! These are internal worker commands, never deserialized client requests.
mod guards;
mod publish;
use crate::{
    control::ControlStore,
    management::ManagementError,
    operation::{self, OperationRecord, Outcome},
};
pub(crate) use guards::check_commit_in;
use openmis_domain::{
    catalog::CatalogRelease,
    metadata::preview_record::{ApprovedSource, ModelPreview},
    proposal::{Proposal, ReviewEvidence},
};
pub(crate) use publish::publish_in;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::PgConnection;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActivationIntent {
    pub preview_id: String,
    pub preview_revision: String,
    pub catalog_release: CatalogRelease,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActivationResult {
    pub native_revision: String,
    pub applied_at: String,
    pub review_evidence: Vec<ReviewEvidence>,
    pub evidence_valid_until: Option<i64>,
    pub result_body: String,
    pub result_identity: Value,
}
pub fn model_id(package: &str, generation: &str) -> String {
    let material = serde_json::to_vec(&(package, generation)).expect("String pairs serialize");
    format!("model:{:x}", Sha256::digest(material))
}
fn unavailable(_: sqlx::Error) -> ManagementError {
    ManagementError::Unavailable
}
fn encode<T: Serialize>(v: &T) -> Result<Value, ManagementError> {
    let value = serde_json::to_value(v).map_err(|_| ManagementError::Invalid)?;
    if value.to_string().len() > 4 * 1024 * 1024 {
        return Err(ManagementError::Capacity);
    }
    Ok(value)
}
pub(crate) async fn catalog_lock(c: &mut PgConnection) -> Result<(), ManagementError> {
    sqlx::query(
        "SELECT pg_advisory_xact_lock(hashtextextended('openmis:model-catalog-publication',0))",
    )
    .execute(c)
    .await
    .map_err(unavailable)?;
    Ok(())
}
async fn preview_in(c: &mut PgConnection, id: &str) -> Result<ModelPreview, ManagementError> {
    let v:Value=sqlx::query_scalar("SELECT document FROM openmis_control.model_preview WHERE installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) AND id=$1").bind(id).fetch_optional(c).await.map_err(unavailable)?.ok_or(ManagementError::NotFound)?;
    serde_json::from_value(v).map_err(|_| ManagementError::Unavailable)
}
async fn intent_in(
    c: &mut PgConnection,
    id: &str,
) -> Result<Option<(ActivationIntent, Option<String>)>, ManagementError> {
    let row:Option<(Value,Option<String>)>=sqlx::query_as("SELECT document,catalog_document FROM openmis_control.model_activation_intent WHERE operation_id=$1").bind(id).fetch_optional(c).await.map_err(unavailable)?;
    row.map(|(v, s)| {
        Ok((
            serde_json::from_value(v).map_err(|_| ManagementError::Unavailable)?,
            s,
        ))
    })
    .transpose()
}
async fn result_in(
    c: &mut PgConnection,
    id: &str,
) -> Result<Option<ActivationResult>, ManagementError> {
    let row: Option<Value> = sqlx::query_scalar(
        "SELECT document FROM openmis_control.model_activation_result WHERE operation_id=$1",
    )
    .bind(id)
    .fetch_optional(c)
    .await
    .map_err(unavailable)?;
    row.map(|v| serde_json::from_value(v).map_err(|_| ManagementError::Unavailable))
        .transpose()
}
async fn writable(
    c: &mut PgConnection,
    id: &str,
    epoch: i64,
) -> Result<OperationRecord, ManagementError> {
    crate::participant::lock_operation(c, id, epoch, false)
        .await
        .map_err(|_| ManagementError::Unavailable)?;
    let op = operation::load(c, id)
        .await
        .map_err(|_| ManagementError::Unavailable)?
        .ok_or(ManagementError::NotFound)?;
    if !op.coordinated
        || op.operation_id != "apply_model_preview"
        || op.decision.is_some()
        || op.cancel_requested
        || op.state.terminal()
    {
        return Err(ManagementError::Precondition);
    }
    Ok(op)
}
impl ControlStore {
    pub async fn stage_model_activation(
        &self,
        id: &str,
        epoch: i64,
        intent: ActivationIntent,
        document: Option<&str>,
    ) -> Result<(), ManagementError> {
        let value = encode(&intent)?;
        if document.is_some_and(|s| s.len() > 64 * 1024 * 1024) {
            return Err(ManagementError::Capacity);
        }
        let mut tx = self.pool.begin().await.map_err(unavailable)?;
        let op = writable(&mut tx, id, epoch).await?;
        catalog_lock(&mut tx).await?;
        let preview = preview_in(&mut tx, &intent.preview_id).await?;
        guards::preview(&mut tx, &op, &intent, &preview).await?;
        guards::source(&mut tx, &intent, &preview).await?;
        guards::artifact(&mut tx, &intent, document).await?;
        sqlx::query("INSERT INTO openmis_control.model_activation_intent(operation_id,installation_id,preview_id,document,catalog_document) SELECT $1,id,$2,$3,$4 FROM openmis_control.installation WHERE singleton ON CONFLICT DO NOTHING")
            .bind(id).bind(&intent.preview_id).bind(&value).bind(document).execute(&mut *tx).await.map_err(unavailable)?;
        let existing = intent_in(&mut tx, id)
            .await?
            .ok_or(ManagementError::Unavailable)?;
        if existing.0 != intent || existing.1.as_deref() != document {
            return Err(ManagementError::Conflict);
        }
        tx.commit().await.map_err(unavailable)
    }
    pub async fn seal_model_activation(
        &self,
        id: &str,
        epoch: i64,
        mut result: ActivationResult,
    ) -> Result<(), ManagementError> {
        let mut decision = crate::decision::DecisionInput {
            outcome: Outcome::Commit,
            result_body: Some(result.result_body),
            result_identity: Some(result.result_identity.clone()),
            error_code: None,
            max_result_bytes: 4 * 1024 * 1024,
        };
        crate::decision::validate(&mut decision).map_err(|_| ManagementError::Invalid)?;
        result.result_body = decision.result_body.ok_or(ManagementError::Invalid)?;
        let value = encode(&result)?;
        let mut tx = self.pool.begin().await.map_err(unavailable)?;
        let op = writable(&mut tx, id, epoch).await?;
        catalog_lock(&mut tx).await?;
        let (intent, _) = intent_in(&mut tx, id)
            .await?
            .ok_or(ManagementError::NotFound)?;
        let preview = preview_in(&mut tx, &intent.preview_id).await?;
        guards::preview(&mut tx, &op, &intent, &preview).await?;
        let source = guards::source(&mut tx, &intent, &preview).await?;
        guards::result(&mut tx, &op, &preview, &result, source.as_ref()).await?;
        sqlx::query("INSERT INTO openmis_control.model_activation_result(operation_id,document) VALUES($1,$2) ON CONFLICT DO NOTHING").bind(id).bind(&value).execute(&mut *tx).await.map_err(unavailable)?;
        if result_in(&mut tx, id).await?.as_ref() != Some(&result) {
            return Err(ManagementError::Conflict);
        }
        tx.commit().await.map_err(unavailable)
    }
    pub async fn model_activation(
        &self,
        id: &str,
    ) -> Result<Option<(ActivationIntent, Option<ActivationResult>)>, ManagementError> {
        let mut c = self.pool.acquire().await.map_err(unavailable)?;
        match intent_in(&mut c, id).await? {
            None => Ok(None),
            Some((intent, _)) => Ok(Some((intent, result_in(&mut c, id).await?))),
        }
    }
    pub async fn model_application(&self, id: &str) -> Result<Option<Value>, ManagementError> {
        sqlx::query_scalar("SELECT document FROM openmis_control.model_application WHERE installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) AND id=$1").bind(id).fetch_optional(&self.pool).await.map_err(unavailable)
    }
}
