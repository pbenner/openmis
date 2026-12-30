//! An already-open immutable descriptor may outlive its own same-owner
//! replacement. All other publication barriers still govern stream access.
use super::{Publication, PublicationError, ReadVersion};
use crate::file_extensions::OwnerRef;
use openmis_compatibility::openbis_7_0::records::{ACCESS_RESOURCE, DEFINITION_RESOURCE};
use sqlx::Row;
use std::sync::Arc;
use tokio::{
    sync::{OwnedSemaphorePermit, Semaphore},
    time::Instant,
};

pub struct PinnedFilePermit {
    owner: Arc<Semaphore>,
    _budget: OwnedSemaphorePermit,
    resources: Vec<String>,
    file_id: String,
    file_owner: OwnerRef,
    before: ReadVersion,
    deadline: Instant,
}

impl Publication {
    async fn pinned_snapshot(
        &self,
        resources: &[String],
        file_id: &str,
        owner: &OwnerRef,
    ) -> Result<ReadVersion, PublicationError> {
        // The exception is bound to the immutable admitted transfer identity,
        // never a caller-provided operation ID or a broad operation-kind bypass.
        // Access/definition barriers are never exceptions, even for that intent.
        let rows = sqlx::query(
            "SELECT i.id,i.epoch,i.active_family,i.mode,coalesce(v.version,0) AS version,
             EXISTS(SELECT 1 FROM openmis_control.publication_barrier b
                WHERE b.resource=q.resource AND
                (q.resource=ANY($4::text[]) OR NOT EXISTS(
                    SELECT 1 FROM openmis_control.transfer t
                    WHERE t.operation_id=b.operation_id AND t.installation_id=i.id
                      AND t.state='publishing' AND t.owner=$3
                      AND t.identity->'target'->>'kind'='entity_file_replacement'
                      AND t.identity->'target'->>'file_id'=$2))) AS blocked
             FROM unnest($1::text[]) WITH ORDINALITY AS q(resource,ordinal)
             CROSS JOIN openmis_control.installation i
             LEFT JOIN openmis_control.publication_version v ON v.resource=q.resource
             WHERE i.singleton ORDER BY q.ordinal",
        )
        .bind(resources)
        .bind(file_id)
        .bind(serde_json::to_value(owner).map_err(|_| PublicationError::Invalid)?)
        .bind([ACCESS_RESOURCE, DEFINITION_RESOURCE])
        .fetch_all(&self.store.pool)
        .await
        .map_err(|_| PublicationError::Unavailable)?;
        if rows.len() != resources.len()
            || rows.iter().any(|r| {
                r.get::<bool, _>("blocked")
                    || r.get::<&str, _>("active_family") != "openmis"
                    || !matches!(r.get::<&str, _>("mode"), "enabled" | "blocked")
            })
        {
            return Err(PublicationError::Unavailable);
        }
        Ok(ReadVersion {
            installation: rows[0].get("id"),
            epoch: rows[0].get("epoch"),
            versions: rows.iter().map(|r| r.get("version")).collect(),
        })
    }

    /// Only for bytes from a descriptor already pinned by a normal authorized
    /// download. This does not authorize metadata, new downloads or file access.
    /// Recheck native permissions and current file ownership inside the permit.
    pub async fn enter_pinned_file(
        &self,
        resources: Vec<String>,
        file_id: &str,
        owner: &OwnerRef,
    ) -> Result<PinnedFilePermit, PublicationError> {
        if [file_id, &owner.id]
            .iter()
            .any(|s| s.is_empty() || s.len() > 512 || s.chars().any(char::is_control))
            || !matches!(owner.kind.as_str(), "objects" | "collections")
        {
            return Err(PublicationError::Invalid);
        }
        let resources = self.resources(resources)?;
        // Canonical access and schema semantics must always be represented.
        if [ACCESS_RESOURCE, DEFINITION_RESOURCE]
            .iter()
            .any(|r| resources.binary_search(&r.to_string()).is_err())
            || resources.binary_search(&owner.scope()).is_err()
        {
            return Err(PublicationError::Invalid);
        }
        let budget = self
            .budget
            .clone()
            .try_acquire_owned()
            .map_err(|_| PublicationError::Capacity)?;
        let deadline = Instant::now() + self.limits.deadline;
        let before =
            tokio::time::timeout_at(deadline, self.pinned_snapshot(&resources, file_id, owner))
                .await
                .map_err(|_| PublicationError::Unavailable)??;
        Ok(PinnedFilePermit {
            owner: self.budget.clone(),
            _budget: budget,
            resources,
            file_id: file_id.into(),
            file_owner: owner.clone(),
            before,
            deadline,
        })
    }

    pub async fn finish_pinned_file(
        &self,
        permit: PinnedFilePermit,
    ) -> Result<(), PublicationError> {
        if !Arc::ptr_eq(&self.budget, &permit.owner) || Instant::now() >= permit.deadline {
            return Err(PublicationError::Unavailable);
        }
        let after = tokio::time::timeout_at(
            permit.deadline,
            self.pinned_snapshot(&permit.resources, &permit.file_id, &permit.file_owner),
        )
        .await
        .map_err(|_| PublicationError::Unavailable)??;
        if after != permit.before {
            return Err(PublicationError::Unavailable);
        }
        Ok(())
    }
}
