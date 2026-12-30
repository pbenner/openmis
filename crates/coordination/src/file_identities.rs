//! Control-only mutable-file identities. A native path is a checked locator,
//! never the identity of a file. Publication changes heads atomically with receipts.
mod publication;
mod types;
use crate::{
    control::ControlStore,
    file_extensions::OwnerRef,
    management::ManagementError,
    operation::{self, OperationRecord},
};
pub(crate) use publication::{check_commit_in, publish_in};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::PgConnection;
pub use types::{BindingChange, FileBinding, FileObservation};
fn fail(_: sqlx::Error) -> ManagementError {
    ManagementError::Unavailable
}

pub(crate) async fn binding_in(
    c: &mut PgConnection,
    id: &str,
) -> Result<Option<FileBinding>, ManagementError> {
    let value: Option<Value> = sqlx::query_scalar("SELECT binding FROM openmis_control.file_identity_head WHERE installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) AND file_id=$1")
        .bind(id).fetch_optional(c).await.map_err(fail)?;
    value
        .map(|v| serde_json::from_value(v).map_err(|_| ManagementError::Unavailable))
        .transpose()
}
async fn alias_in(
    c: &mut PgConnection,
    resource: &str,
    key: &str,
) -> Result<Option<String>, ManagementError> {
    sqlx::query_scalar("SELECT file_id FROM openmis_control.file_object_alias WHERE installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) AND resource=$1 AND object_key=$2")
        .bind(resource).bind(key).fetch_optional(c).await.map_err(fail)
}
async fn insert_in(c: &mut PgConnection, binding: &FileBinding) -> Result<(), ManagementError> {
    sqlx::query("INSERT INTO openmis_control.file_identity(installation_id,id) SELECT id,$1 FROM openmis_control.installation WHERE singleton ON CONFLICT DO NOTHING")
        .bind(&binding.id).execute(&mut *c).await.map_err(fail)?;
    sqlx::query("INSERT INTO openmis_control.file_object_alias(installation_id,resource,object_key,file_id) SELECT id,$1,$2,$3 FROM openmis_control.installation WHERE singleton ON CONFLICT DO NOTHING")
        .bind(&binding.resource).bind(&binding.object_key).bind(&binding.id).execute(&mut *c).await.map_err(fail)?;
    if alias_in(c, &binding.resource, &binding.object_key)
        .await?
        .as_deref()
        != Some(&binding.id)
    {
        return Err(ManagementError::Conflict);
    }
    sqlx::query("INSERT INTO openmis_control.file_identity_head(installation_id,file_id,binding) SELECT id,$1,$2 FROM openmis_control.installation WHERE singleton ON CONFLICT(installation_id,file_id) DO UPDATE SET binding=excluded.binding")
        .bind(&binding.id).bind(serde_json::to_value(binding).map_err(|_|ManagementError::Invalid)?).execute(c).await.map_err(fail)?;
    Ok(())
}
/// Called only after locking and validating a real publication read permit.
pub(crate) async fn observe_in(
    c: &mut PgConnection,
    mut binding: FileBinding,
) -> Result<FileBinding, ManagementError> {
    binding.validate()?;
    if let Some(id) = alias_in(c, &binding.resource, &binding.object_key).await? {
        binding.id = id;
        let head = binding_in(c, &binding.id)
            .await?
            .ok_or(ManagementError::Precondition)?;
        // A retained old replacement image cannot become the live file again
        // through a listing. Restoring it requires an explicit coordinated change.
        if head.object_key != binding.object_key || head.resource != binding.resource {
            return Err(ManagementError::Precondition);
        }
        if head == binding {
            return Ok(binding);
        }
    } else {
        binding.id = sqlx::query_scalar("SELECT 'entity-file:' || gen_random_uuid()::text")
            .fetch_one(&mut *c)
            .await
            .map_err(fail)?;
    }
    insert_in(c, &binding).await?;
    Ok(binding)
}
pub(crate) async fn intent_in(
    c: &mut PgConnection,
    id: &str,
) -> Result<Option<Vec<BindingChange>>, ManagementError> {
    let value: Option<Value> = sqlx::query_scalar(
        "SELECT document FROM openmis_control.file_identity_intent WHERE operation_id=$1",
    )
    .bind(id)
    .fetch_optional(c)
    .await
    .map_err(fail)?;
    value
        .map(|v| serde_json::from_value(v).map_err(|_| ManagementError::Unavailable))
        .transpose()
}
impl ControlStore {
    /// Internal locator only; callers must authorize the current native owner and
    /// match the filesystem object before exposing even the existence of this ID.
    pub async fn file_binding(&self, id: &str) -> Result<Option<FileBinding>, ManagementError> {
        if id.is_empty() || id.len() > 512 || id.chars().any(char::is_control) {
            return Err(ManagementError::Invalid);
        }
        binding_in(&mut *self.pool.acquire().await.map_err(fail)?, id).await
    }
    pub async fn allocate_file_identity(&self) -> Result<String, ManagementError> {
        sqlx::query_scalar("SELECT 'entity-file:' || gen_random_uuid()::text")
            .fetch_one(&self.pool)
            .await
            .map_err(fail)
    }
    pub async fn stage_file_bindings(
        &self,
        id: &str,
        epoch: i64,
        changes: &[BindingChange],
    ) -> Result<(), ManagementError> {
        types::validate(changes)?;
        let document = serde_json::to_value(changes).map_err(|_| ManagementError::Invalid)?;
        if document.to_string().len() > 8 * 1024 * 1024 {
            return Err(ManagementError::Capacity);
        }
        let mut tx = self.pool.begin().await.map_err(fail)?;
        crate::participant::lock_operation(&mut tx, id, epoch, false)
            .await
            .map_err(|_| ManagementError::Precondition)?;
        let op = operation::load(&mut tx, id)
            .await
            .map_err(|_| ManagementError::Unavailable)?
            .ok_or(ManagementError::NotFound)?;
        if !op.coordinated || op.decision.is_some() || op.cancel_requested || op.state.terminal() {
            return Err(ManagementError::Precondition);
        }
        publication::check(&mut tx, &op, changes).await?;
        sqlx::query("INSERT INTO openmis_control.file_identity_intent(operation_id,document) VALUES($1,$2) ON CONFLICT DO NOTHING")
            .bind(id).bind(document).execute(&mut *tx).await.map_err(fail)?;
        if intent_in(&mut tx, id).await?.as_deref() != Some(changes) {
            return Err(ManagementError::Conflict);
        }
        tx.commit().await.map_err(fail)
    }
    pub async fn file_binding_intent(
        &self,
        id: &str,
    ) -> Result<Option<Vec<BindingChange>>, ManagementError> {
        intent_in(&mut *self.pool.acquire().await.map_err(fail)?, id).await
    }
}
