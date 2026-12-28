//! Stable opaque file IDs retain full native logical paths without placing long
//! or encoded paths in route segments. A reference is never an access capability.
use crate::{control::ControlStore, operation::OperationError};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
fn dataset(value: &str) -> bool {
    !value.is_empty() && value.len() <= 512 && !value.contains('\0')
}
fn path(value: &str) -> bool {
    value.is_empty()
        || (value.len() <= 4096
            && !value.contains(['\0', '\\'])
            && value.split('/').count() <= 64
            && value
                .split('/')
                .all(|c| !c.is_empty() && c != "." && c != ".." && c.len() <= 255))
}
fn id(dataset: &str, path: &str) -> String {
    format!(
        "native-file:{:x}",
        Sha256::digest(
            json!(["native-file/1", dataset, path])
                .to_string()
                .as_bytes()
        )
    )
}
fn valid_id(id: &str) -> bool {
    id.strip_prefix("native-file:").is_some_and(|s| {
        s.len() == 64
            && s.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}
impl ControlStore {
    /// Call only for a currently authorized, publication-checked native listing.
    pub async fn save_file_references(
        &self,
        dataset_id: &str,
        paths: &[String],
    ) -> Result<Vec<String>, OperationError> {
        if !dataset(dataset_id) || paths.len() > 256 || paths.iter().any(|p| !path(p)) {
            return Err(OperationError::Invalid);
        }
        let ids = paths.iter().map(|p| id(dataset_id, p)).collect::<Vec<_>>();
        let rows: Value = paths
            .iter()
            .zip(&ids)
            .map(|(p, id)| json!({"id":id,"path":p}))
            .collect();
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|_| OperationError::Unavailable)?;
        sqlx::query("INSERT INTO openmis_control.file_reference(installation_id,id,dataset_id,logical_path) SELECT i.id,r.id,$1,r.path FROM openmis_control.installation i CROSS JOIN jsonb_to_recordset($2) AS r(id text,path text) WHERE i.singleton ON CONFLICT DO NOTHING")
            .bind(dataset_id).bind(&rows).execute(&mut *tx).await.map_err(|_|OperationError::Unavailable)?;
        let matches:bool=sqlx::query_scalar("SELECT NOT EXISTS(SELECT 1 FROM jsonb_to_recordset($2) AS r(id text,path text) WHERE NOT EXISTS(SELECT 1 FROM openmis_control.file_reference f WHERE f.installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) AND f.id=r.id AND f.dataset_id=$1 AND f.logical_path=r.path))")
            .bind(dataset_id).bind(rows).fetch_one(&mut *tx).await.map_err(|_|OperationError::Unavailable)?;
        if !matches {
            return Err(OperationError::Conflict);
        }
        tx.commit().await.map_err(|_| OperationError::Unavailable)?;
        Ok(ids)
    }
    pub async fn resolve_file_reference(
        &self,
        dataset_id: &str,
        file_id: &str,
    ) -> Result<Option<String>, OperationError> {
        if !dataset(dataset_id) || !valid_id(file_id) {
            return Err(OperationError::Invalid);
        }
        sqlx::query_scalar("SELECT logical_path FROM openmis_control.file_reference WHERE installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) AND dataset_id=$1 AND id=$2")
            .bind(dataset_id).bind(file_id).fetch_optional(&self.pool).await.map_err(|_|OperationError::Unavailable)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn identifiers_preserve_exact_logical_names_and_do_not_accept_host_paths() {
        assert_ne!(id("a", "b/c"), id("a/b", "c"));
        assert_ne!(id("a", "reference ü.bin"), id("a", "reference u.bin"));
        assert!(valid_id(&id("a", "reference ü.bin")));
        assert!(path(""));
        assert!(path("folder ü/file%name"));
        for p in [
            "/etc/passwd",
            "../secret",
            "a/../b",
            "a//b",
            "a\\b",
            "a/./b",
        ] {
            assert!(!path(p));
        }
    }
}
