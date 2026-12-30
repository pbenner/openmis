//! OpenMIS-only file annotations and named immutable version manifests. These
//! trusted worker methods require current native authorization and file-version
//! validation by the caller. Neither staging nor reading grants file access.
mod guards;
mod publication;
mod reads;
mod receipt;
mod types;
use crate::{
    control::ControlStore,
    management::ManagementError,
    operation::{self, OperationRecord},
};
pub(crate) use guards::check_commit_in;
pub(crate) use publication::publish_in;
pub use reads::{CapturedVersion, SnapshotSummary};
pub(crate) use receipt::complete_in as complete_receipt_in;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{PgConnection, Row};
pub use types::*;

fn unavailable(_: sqlx::Error) -> ManagementError {
    ManagementError::Unavailable
}
async fn intent_in(
    c: &mut PgConnection,
    id: &str,
) -> Result<Option<ExtensionIntent>, ManagementError> {
    let value: Option<Value> = sqlx::query_scalar(
        "SELECT document FROM openmis_control.file_extension_intent WHERE operation_id=$1",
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
    /// Private immutable worker input, never a public snapshot/annotation view.
    pub async fn file_extension_intent(
        &self,
        id: &str,
    ) -> Result<Option<ExtensionIntent>, ManagementError> {
        intent_in(&mut *self.pool.acquire().await.map_err(unavailable)?, id).await
    }
    /// Seals exact metadata and its receipt template before the irreversible decision.
    /// The caller retains native locks and must recheck access before preparation.
    pub async fn stage_file_extension(
        &self,
        id: &str,
        epoch: i64,
        intent: &ExtensionIntent,
    ) -> Result<(), ManagementError> {
        intent.effect.validate()?;
        let value = serde_json::to_value(intent).map_err(|_| ManagementError::Invalid)?;
        if value.to_string().len() > 8 * 1024 * 1024 {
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
        guards::request(&op, intent)?;
        receipt::render(intent, &op, None)?;
        guards::result(
            intent,
            Some(&intent.result_body),
            Some(&intent.result_identity),
        )?;
        guards::current(&mut tx, intent).await?;
        sqlx::query("INSERT INTO openmis_control.file_extension_intent(operation_id,document) VALUES($1,$2) ON CONFLICT DO NOTHING").bind(id).bind(value).execute(&mut *tx).await.map_err(unavailable)?;
        if intent_in(&mut tx, id).await?.as_ref() != Some(intent) {
            return Err(ManagementError::Conflict);
        }
        tx.commit().await.map_err(unavailable)
    }
    /// Internal read. The server combines this with authorized, version-pinned
    /// native file facts under the owner's publication barrier.
    pub async fn file_annotation(
        &self,
        owner: &OwnerRef,
        id: &str,
    ) -> Result<Option<FileAnnotation>, ManagementError> {
        types::identity(id)?;
        let mut c = self.pool.acquire().await.map_err(unavailable)?;
        annotation_in(&mut c, owner, id).await
    }
    /// Private immutable manifest; never serialize directly as a public response.
    pub async fn file_snapshot(&self, id: &str) -> Result<Option<FileSnapshot>, ManagementError> {
        types::identity(id)?;
        let row=sqlx::query("SELECT manifest,operation_id,actor_id,to_char(created_at AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') AS at FROM openmis_control.file_snapshot s WHERE installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) AND id=$1 AND NOT EXISTS(SELECT 1 FROM openmis_control.file_snapshot_deletion d WHERE d.installation_id=s.installation_id AND d.snapshot_id=s.id)").bind(id).fetch_optional(&self.pool).await.map_err(unavailable)?;
        row.map(|r| {
            Ok(FileSnapshot {
                manifest: serde_json::from_value(r.get("manifest"))
                    .map_err(|_| ManagementError::Unavailable)?,
                revision: r.get("operation_id"),
                actor_id: r.get("actor_id"),
                at: r.get("at"),
            })
        })
        .transpose()
    }
}
async fn annotation_in(
    c: &mut PgConnection,
    owner: &OwnerRef,
    id: &str,
) -> Result<Option<FileAnnotation>, ManagementError> {
    let binding = crate::file_identities::binding_in(c, id).await?;
    if binding.as_ref().is_some_and(|b| &b.owner != owner) {
        return Err(ManagementError::Precondition);
    }
    if binding.is_none() {
        let retired:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM openmis_control.file_identity WHERE installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) AND id=$1)")
            .bind(id).fetch_one(&mut *c).await.map_err(unavailable)?;
        if retired {
            return Err(ManagementError::Precondition);
        }
    }
    let row=sqlx::query("SELECT e.*,to_char(e.modified_at AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') AS at FROM openmis_control.file_annotation_head h JOIN openmis_control.file_annotation_event e ON e.operation_id=h.operation_id WHERE h.installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) AND h.file_id=$1").bind(id).fetch_optional(c).await.map_err(unavailable)?;
    row.map(|r| {
        let actual = OwnerRef {
            kind: r.get("owner_kind"),
            id: r.get("owner_id"),
        };
        if binding.is_none() && actual != *owner {
            return Err(ManagementError::Precondition);
        }
        Ok(FileAnnotation {
            // Audit events keep the historical owner; the current projection
            // follows only a verified, coordinated file identity binding.
            owner: binding.as_ref().map_or(actual, |b| b.owner.clone()),
            file_id: id.into(),
            revision: r.get("operation_id"),
            content: serde_json::from_value(r.get("content"))
                .map_err(|_| ManagementError::Unavailable)?,
            actor_id: r.get("actor_id"),
            at: r.get("at"),
        })
    })
    .transpose()
}
