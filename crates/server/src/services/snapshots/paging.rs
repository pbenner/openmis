use super::*;
use openmis_coordination::{management::ManagementError, operation::OperationError};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Cursor {
    revision: String,
    after: String,
}
pub(super) fn limit(limit: u32) -> Result<(), StorageError> {
    if (1..=200).contains(&limit) {
        Ok(())
    } else {
        Err(StorageError::InvalidPath)
    }
}
pub(super) fn control_error(error: ManagementError) -> StorageError {
    match error {
        ManagementError::Invalid => StorageError::InvalidPath,
        ManagementError::NotFound => StorageError::NotFound,
        ManagementError::Capacity => StorageError::Capacity,
        _ => StorageError::Unavailable,
    }
}
fn cursor_error(error: OperationError) -> StorageError {
    super::super::records::cursor_error(error).into()
}
impl SnapshotServices {
    pub(super) async fn restore(
        &self,
        actor: &str,
        query: &Value,
        token: Option<&str>,
        revision: &str,
    ) -> Result<Option<String>, StorageError> {
        let Some(token) = token else {
            return Ok(None);
        };
        let cursor: Cursor = serde_json::from_value(
            self.control
                .resolve_read_cursor(actor, query, token)
                .await
                .map_err(cursor_error)?,
        )
        .map_err(|_| StorageError::Unavailable)?;
        if cursor.revision != revision {
            return Err(StorageError::StaleCursor);
        }
        Ok(Some(cursor.after))
    }
    pub(super) async fn save(
        &self,
        actor: &str,
        query: &Value,
        next: Option<String>,
        revision: &str,
    ) -> Result<Option<String>, StorageError> {
        let Some(after) = next else {
            return Ok(None);
        };
        self.control
            .save_read_cursor(
                actor,
                query,
                &serde_json::to_value(Cursor {
                    revision: revision.into(),
                    after,
                })
                .map_err(|_| StorageError::Unavailable)?,
            )
            .await
            .map(Some)
            .map_err(cursor_error)
    }
}
