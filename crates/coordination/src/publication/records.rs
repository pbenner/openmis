use super::{Publication, PublicationError, ReadVersion};
use openmis_compatibility::openbis_7_0::records::{
    ACCESS_RESOURCE, DEFINITION_RESOURCE, ReadBarrier, ReadError,
};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use tokio::{
    sync::{OwnedSemaphorePermit, Semaphore},
    time::Instant,
};

/// Private snapshot and budget ownership. Construction is restricted to the
/// actual control-store publication implementation; completion consumes it.
pub struct RecordPermit {
    owner: Arc<Semaphore>,
    _budget: OwnedSemaphorePermit,
    resources: Vec<String>,
    before: ReadVersion,
    revision: String,
    cursor_revision: String,
    deadline: Instant,
}
fn failure(error: PublicationError) -> ReadError {
    match error {
        PublicationError::Invalid => ReadError::Invalid,
        PublicationError::Capacity => ReadError::Capacity,
        _ => ReadError::Unavailable,
    }
}
pub(super) fn revision(resources: &[String], version: &ReadVersion, query_only: bool) -> String {
    let mut digest = Sha256::new();
    digest.update((version.installation.len() as u64).to_be_bytes());
    digest.update(&version.installation);
    digest.update(version.epoch.to_be_bytes());
    for (resource, value) in resources.iter().zip(&version.versions) {
        if query_only
            && resource != ACCESS_RESOURCE
            && resource != DEFINITION_RESOURCE
            && !resource.starts_with("records:")
        {
            continue;
        }
        digest.update((resource.len() as u64).to_be_bytes());
        digest.update(resource);
        digest.update(value.to_be_bytes());
    }
    format!("{:x}", digest.finalize())
}
impl ReadBarrier for Publication {
    type Permit = RecordPermit;
    async fn enter(&self, resources: Vec<String>) -> Result<RecordPermit, ReadError> {
        let resources = self.resources(resources).map_err(failure)?;
        let budget = self
            .budget
            .clone()
            .try_acquire_owned()
            .map_err(|_| ReadError::Capacity)?;
        let deadline = Instant::now() + self.limits.deadline;
        let before = tokio::time::timeout_at(deadline, self.wait_snapshot(&resources))
            .await
            .map_err(|_| ReadError::Unavailable)?
            .map_err(failure)?;
        Ok(RecordPermit {
            owner: self.budget.clone(),
            _budget: budget,
            revision: revision(&resources, &before, false),
            cursor_revision: revision(&resources, &before, true),
            resources,
            before,
            deadline,
        })
    }
    fn revision<'a>(&self, permit: &'a RecordPermit) -> &'a str {
        &permit.revision
    }
    fn cursor_revision<'a>(&self, permit: &'a RecordPermit) -> &'a str {
        &permit.cursor_revision
    }
    fn record_revision(
        &self,
        permit: &RecordPermit,
        resources: &[String],
    ) -> Result<String, ReadError> {
        if !Arc::ptr_eq(&self.budget, &permit.owner)
            || resources.is_empty()
            || resources.windows(2).any(|p| p[0] >= p[1])
            || tokio::time::Instant::now() >= permit.deadline
        {
            return Err(ReadError::Unavailable);
        }
        let versions = resources
            .iter()
            .map(|resource| {
                let index = permit
                    .resources
                    .binary_search(resource)
                    .map_err(|_| ReadError::Unavailable)?;
                permit
                    .before
                    .versions
                    .get(index)
                    .copied()
                    .ok_or(ReadError::Unavailable)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let version = ReadVersion {
            installation: permit.before.installation.clone(),
            epoch: permit.before.epoch,
            versions,
        };
        Ok(revision(resources, &version, false))
    }
    async fn finish(&self, permit: RecordPermit) -> Result<(), ReadError> {
        if !Arc::ptr_eq(&self.budget, &permit.owner) || Instant::now() >= permit.deadline {
            return Err(ReadError::Unavailable);
        }
        tokio::time::timeout_at(
            permit.deadline,
            self.recheck(&permit.resources, &permit.before),
        )
        .await
        .map_err(|_| ReadError::Unavailable)?
        .map_err(failure)
    }
}

impl RecordPermit {
    /// The page already owns one active read. Borrow it exclusively while
    /// hydrating candidates one at a time. Each detail still acquires and
    /// verifies its own publication snapshot, including its dependencies.
    pub fn serial_reads<'a>(
        &'a mut self,
        publication: &'a Publication,
    ) -> Result<impl ReadBarrier + 'a, ReadError> {
        if !Arc::ptr_eq(&publication.budget, &self.owner) {
            return Err(ReadError::Unavailable);
        }
        let remaining = self.deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(ReadError::Unavailable);
        }
        let mut limits = publication.limits;
        limits.max_active_reads = 1;
        limits.deadline = remaining;
        limits.max_wait = limits.max_wait.min(remaining);
        Publication::new(publication.store.clone(), limits).map_err(failure)
    }

    /// Extend a page's observation before accessing another candidate batch.
    /// The original versions stay pinned through the final page recheck.
    pub async fn include_candidates(
        &mut self,
        publication: &Publication,
        candidates: Vec<String>,
    ) -> Result<(), ReadError> {
        if !Arc::ptr_eq(&publication.budget, &self.owner) || Instant::now() >= self.deadline {
            return Err(ReadError::Unavailable);
        }
        let mut extra = publication.resources(candidates).map_err(failure)?;
        extra.retain(|key| self.resources.binary_search(key).is_err());
        if extra.is_empty() {
            return Ok(());
        }
        if self.resources.len() + extra.len() > publication.limits.max_resources {
            return Err(ReadError::Capacity);
        }
        let observed = tokio::time::timeout_at(self.deadline, publication.wait_snapshot(&extra))
            .await
            .map_err(|_| ReadError::Unavailable)?
            .map_err(failure)?;
        if observed.installation != self.before.installation || observed.epoch != self.before.epoch
        {
            return Err(ReadError::Unavailable);
        }
        let mut entries: Vec<_> = self
            .resources
            .drain(..)
            .zip(self.before.versions.drain(..))
            .chain(extra.into_iter().zip(observed.versions))
            .collect();
        entries.sort_unstable();
        (self.resources, self.before.versions) = entries.into_iter().unzip();
        self.revision = revision(&self.resources, &self.before, false);
        self.cursor_revision = revision(&self.resources, &self.before, true);
        Ok(())
    }

    pub(super) async fn lock_file_observation(
        &self,
        publication: &Publication,
        connection: &mut sqlx::PgConnection,
        scopes: &[String],
    ) -> Result<(), PublicationError> {
        if !Arc::ptr_eq(&publication.budget, &self.owner)
            || Instant::now() >= self.deadline
            || scopes
                .iter()
                .any(|scope| self.resources.binary_search(scope).is_err())
        {
            return Err(PublicationError::Unavailable);
        }
        // Admission, publication and fencing acquire UPDATE on this same row.
        // Hold only across bounded control writes, never filesystem work.
        sqlx::query("SELECT singleton FROM openmis_control.installation WHERE singleton FOR SHARE")
            .fetch_one(&mut *connection)
            .await
            .map_err(|_| PublicationError::Unavailable)?;
        if publication.snapshot_in(connection, &self.resources).await? != self.before {
            return Err(PublicationError::Unavailable);
        }
        Ok(())
    }
    pub(super) fn check_files(
        &self,
        publication: &Publication,
        files: &super::CommittedFiles,
    ) -> Result<(), PublicationError> {
        let resource =
            openmis_compatibility::openbis_7_0::storage::storage_resource(&files.resource);
        if !Arc::ptr_eq(&publication.budget, &self.owner)
            || Instant::now() >= self.deadline
            || self.resources.binary_search(&resource).is_err()
        {
            return Err(PublicationError::Unavailable);
        }
        if self.before.installation != files.installation {
            return Err(PublicationError::Verification);
        }
        Ok(())
    }
}
