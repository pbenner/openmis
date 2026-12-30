//! Shared revision evidence for management reads and conditional control writes.
use super::{ControlStore, ManagementError};
use serde_json::Value;
use sha2::{Digest, Sha256};
fn failure(_: sqlx::Error) -> ManagementError {
    ManagementError::Unavailable
}
impl ControlStore {
    /// Server-owned resource names only; checks barriers and versions in one snapshot.
    pub(crate) async fn management_read_revision(
        &self,
        resources: &[&str],
    ) -> Result<String, ManagementError> {
        let mut connection = self.pool.acquire().await.map_err(failure)?;
        management_read_revision_in(&mut connection, resources).await
    }
}
// Used under the installation row lock by durable control mutations.
pub(crate) async fn management_read_revision_in(
    connection: &mut sqlx::PgConnection,
    resources: &[&str],
) -> Result<String, ManagementError> {
    let value: Value = sqlx::query_scalar("SELECT jsonb_build_array(i.id,i.epoch,(SELECT jsonb_agg(jsonb_build_array(q.resource,coalesce(v.version,0)) ORDER BY q.resource) FROM unnest($1::text[]) q(resource) LEFT JOIN openmis_control.publication_version v USING(resource))) FROM openmis_control.installation i WHERE i.singleton AND NOT EXISTS(SELECT 1 FROM openmis_control.publication_barrier WHERE resource=ANY($1))")
            .bind(resources).fetch_optional(connection).await.map_err(failure)?.ok_or(ManagementError::Unavailable)?;
    Ok(format!(
        "{:x}",
        Sha256::digest(value.to_string().as_bytes())
    ))
}
