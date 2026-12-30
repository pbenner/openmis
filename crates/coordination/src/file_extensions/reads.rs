//! Bounded projections of published group metadata. Authorization belongs to
//! the caller's native owner view; this API never reads retained file bytes.
use super::{ControlStore, ManagementError, OwnerRef, SnapshotFile, types, unavailable};
use sqlx::Row;

pub struct SnapshotSummary {
    pub id: String,
    pub owner: OwnerRef,
    pub label: String,
    pub file_count: u64,
    pub revision: String,
    pub actor_id: String,
    pub at: String,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapturedVersion {
    pub owner: OwnerRef,
    pub file: SnapshotFile,
}
impl ControlStore {
    /// Resolve a known captured version without granting access to its owner.
    /// Retiring a group does not purge native versions, so its immutable audit
    /// manifest remains a valid locator for already-known version tokens.
    pub async fn captured_file_version(
        &self,
        file_id: &str,
        version: &str,
    ) -> Result<Option<CapturedVersion>, ManagementError> {
        types::identity(file_id)?;
        types::identity(version)?;
        let rows = sqlx::query(
            "SELECT owner_kind,owner_id,
                    jsonb_path_query_first(manifest,'$.entries[*] ? (@.file_id == $file && @.version == $version)',
                        jsonb_build_object('file',$1::text,'version',$2::text)) AS entry
             FROM openmis_control.file_snapshot
             WHERE installation_id=(SELECT id FROM openmis_control.installation WHERE singleton)
               AND manifest @> jsonb_build_object('entries',jsonb_build_array(jsonb_build_object('file_id',$1::text,'version',$2::text)))
             ORDER BY id LIMIT 2"
        ).bind(file_id).bind(version).fetch_all(&self.pool).await.map_err(unavailable)?;
        let mut found = None;
        for row in rows {
            let candidate = CapturedVersion {
                owner: OwnerRef {
                    kind: row.get("owner_kind"),
                    id: row.get("owner_id"),
                },
                file: serde_json::from_value(row.get("entry"))
                    .map_err(|_| ManagementError::Unavailable)?,
            };
            if candidate.file.file_id != file_id
                || candidate.file.version != version
                || found.as_ref().is_some_and(|prior| prior != &candidate)
            {
                return Err(ManagementError::Unavailable);
            }
            found = Some(candidate);
        }
        Ok(found)
    }
    /// Keyset page, including at most one look-ahead row. Do not select complete
    /// manifests here: each manifest may independently occupy eight MiB.
    pub async fn file_snapshot_summaries(
        &self,
        owner: &OwnerRef,
        after: Option<&str>,
        limit: u32,
    ) -> Result<Vec<SnapshotSummary>, ManagementError> {
        owner.domain()?;
        if !(1..=256).contains(&limit) {
            return Err(ManagementError::Invalid);
        }
        if let Some(after) = after {
            types::identity(after)?;
        }
        let rows = sqlx::query(
            "SELECT id,operation_id,manifest->>'label' AS label,
                    jsonb_array_length(manifest->'entries')::bigint AS file_count,actor_id,
                    to_char(created_at AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') AS at
             FROM openmis_control.file_snapshot s
             WHERE installation_id=(SELECT id FROM openmis_control.installation WHERE singleton)
               AND owner_kind=$1 AND owner_id=$2 AND ($3::text IS NULL OR id>$3)
               AND NOT EXISTS(SELECT 1 FROM openmis_control.file_snapshot_deletion d
                              WHERE d.installation_id=s.installation_id AND d.snapshot_id=s.id)
             ORDER BY id LIMIT $4",
        )
        .bind(&owner.kind)
        .bind(&owner.id)
        .bind(after)
        .bind(i64::from(limit) + 1)
        .fetch_all(&self.pool)
        .await
        .map_err(unavailable)?;
        rows.into_iter()
            .map(|r| {
                Ok(SnapshotSummary {
                    id: r.get("id"),
                    owner: owner.clone(),
                    label: r.get("label"),
                    file_count: u64::try_from(r.get::<i64, _>("file_count"))
                        .map_err(|_| ManagementError::Unavailable)?,
                    revision: r.get("operation_id"),
                    actor_id: r.get("actor_id"),
                    at: r.get("at"),
                })
            })
            .collect()
    }
}
