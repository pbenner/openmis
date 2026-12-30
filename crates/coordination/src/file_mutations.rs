//! Private immutable worker verification input. The versioned server adapter
//! certifies the native after-image; this document alone grants no authority.
use crate::{control::ControlStore, management::ManagementError, operation};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::PgConnection;

pub const FORMAT: &str = "openmis.afs-mutation/1";
pub const OPERATIONS: &[&str] = &[
    "create_directory",
    "update_entity_file",
    "move_entity_file",
    "copy_entity_file",
    "trash_entity_file",
    "restore_entity_file",
    "purge_entity_file",
    "create_snapshot",
    "delete_snapshot",
];
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileMutationIntent {
    pub format: String,
    pub resource: String,
    pub verification: Value,
    pub result_body: String,
    pub result_identity: Value,
}
fn fail(_: sqlx::Error) -> ManagementError {
    ManagementError::Unavailable
}
async fn read(
    c: &mut PgConnection,
    id: &str,
) -> Result<Option<FileMutationIntent>, ManagementError> {
    let value: Option<Value> = sqlx::query_scalar(
        "SELECT document FROM openmis_control.file_mutation_intent WHERE operation_id=$1",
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
    pub async fn allocate_snapshot_identity(&self) -> Result<String, ManagementError> {
        sqlx::query_scalar("SELECT 'snapshot:' || gen_random_uuid()::text")
            .fetch_one(&self.pool)
            .await
            .map_err(fail)
    }
    /// Compare the sealed worker template with the decision's exact extension
    /// attribution. Recovery cannot substitute a timestamp or a different DTO.
    pub async fn verify_file_mutation_result(
        &self,
        id: &str,
        body: &str,
        identity: &Value,
    ) -> Result<(), ManagementError> {
        let mut c = self.pool.acquire().await.map_err(fail)?;
        let intent = read(&mut c, id).await?.ok_or(ManagementError::NotFound)?;
        let op = operation::load(&mut c, id)
            .await
            .map_err(|_| ManagementError::Unavailable)?
            .ok_or(ManagementError::NotFound)?;
        let at: String = sqlx::query_scalar("SELECT to_char(decided_at AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') FROM openmis_control.decision WHERE operation_id=$1 AND outcome='commit'")
            .bind(id).fetch_one(&mut *c).await.map_err(fail)?;
        let expected = crate::file_extensions::complete_receipt_in(
            &mut c,
            &op,
            Some(&intent.result_body),
            &at,
        )
        .await?
        .unwrap_or(intent.result_body);
        let parse =
            |s: &str| serde_json::from_str::<Value>(s).map_err(|_| ManagementError::Invalid);
        if parse(body)? != parse(&expected)? || identity != &intent.result_identity {
            return Err(ManagementError::Invalid);
        }
        Ok(())
    }
    pub async fn stage_file_mutation(
        &self,
        id: &str,
        epoch: i64,
        intent: &FileMutationIntent,
    ) -> Result<(), ManagementError> {
        if intent.format != FORMAT
            || !intent.verification.is_object()
            || !intent.result_identity.is_object()
            || serde_json::from_str::<Value>(&intent.result_body).is_err()
        {
            return Err(ManagementError::Invalid);
        }
        let value = serde_json::to_value(intent).map_err(|_| ManagementError::Invalid)?;
        if value.to_string().len() > 8_388_608 {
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
        if !op.coordinated
            || !OPERATIONS.contains(&op.operation_id.as_str())
            || op.decision.is_some()
            || op.cancel_requested
            || op.state.terminal()
        {
            return Err(ManagementError::Precondition);
        }
        let participant: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM openmis_control.participant WHERE operation_id=$1 AND resource=$2 AND kind='storage' AND generation_epoch=$3)")
            .bind(id).bind(&intent.resource).bind(epoch).fetch_one(&mut *tx).await.map_err(fail)?;
        if !participant {
            return Err(ManagementError::Invalid);
        }
        sqlx::query("INSERT INTO openmis_control.file_mutation_intent(operation_id,resource,document) VALUES($1,$2,$3) ON CONFLICT DO NOTHING")
            .bind(id).bind(&intent.resource).bind(value).execute(&mut *tx).await.map_err(fail)?;
        if read(&mut tx, id).await?.as_ref() != Some(intent) {
            return Err(ManagementError::Conflict);
        }
        tx.commit().await.map_err(fail)
    }
    pub async fn file_mutation_intent(
        &self,
        id: &str,
    ) -> Result<Option<FileMutationIntent>, ManagementError> {
        read(&mut *self.pool.acquire().await.map_err(fail)?, id).await
    }
}
