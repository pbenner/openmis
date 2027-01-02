//! Durable barriers with optimistic, bounded read validation. Canonical data is
//! exposed only after checking the same versions both before and after the read.
mod files;
mod native_files;
pub use native_files::NativeCommittedFiles;
mod pinned;
pub use pinned::PinnedFilePermit;
mod file_identities;
mod publisher;
mod receipt;
mod records;
mod status;
use crate::{control::ControlStore, operation::OperationError};
pub use files::{CommittedFiles, FileReadSettings, FileSelection, PinnedDownload};
pub use receipt::{ReceiptPermit, ReceiptPublication};
pub use records::RecordPermit;
use serde::Serialize;
use sqlx::{PgConnection, Row};
use std::{fmt, future::Future, io::Write, sync::Arc, time::Duration};
use tokio::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PublicationError {
    Invalid,
    Unavailable,
    Capacity,
    Verification,
    StaleOwner,
}
impl fmt::Display for PublicationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Publication: {self:?}")
    }
}
impl std::error::Error for PublicationError {}
impl From<OperationError> for PublicationError {
    fn from(error: OperationError) -> Self {
        match error {
            OperationError::Invalid => Self::Invalid,
            OperationError::StaleOwner => Self::StaleOwner,
            _ => Self::Unavailable,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadKind {
    Record,
    History,
    Relationships,
    Search,
}
#[derive(Debug, Clone, Copy)]
pub struct ReadLimits {
    pub max_resources: usize,
    pub max_response_bytes: usize,
    pub max_active_reads: usize,
    pub max_wait: Duration,
    pub poll_interval: Duration,
    pub deadline: Duration,
}
#[derive(Clone)]
pub struct Publication {
    store: ControlStore,
    limits: ReadLimits,
    budget: Arc<tokio::sync::Semaphore>,
}
#[derive(PartialEq, Eq)]
struct ReadVersion {
    installation: String,
    epoch: i64,
    versions: Vec<i64>,
}
pub(crate) async fn reserve(
    connection: &mut PgConnection,
    id: &str,
    scopes: &[String],
) -> Result<(), OperationError> {
    sqlx::query("INSERT INTO openmis_control.publication_version(resource,version) SELECT resource,1 FROM unnest($1::text[]) AS resource ON CONFLICT (resource) DO UPDATE SET version=openmis_control.publication_version.version+1")
        .bind(scopes).execute(&mut *connection).await.map_err(|_|OperationError::Unavailable)?;
    sqlx::query("INSERT INTO openmis_control.publication_barrier(resource,operation_id) SELECT resource,$2 FROM unnest($1::text[]) AS resource")
        .bind(scopes).bind(id).execute(connection).await.map_err(|_|OperationError::Unavailable)?;
    Ok(())
}
impl Publication {
    pub fn new(store: ControlStore, limits: ReadLimits) -> Result<Self, PublicationError> {
        if !(1..=65_792).contains(&limits.max_resources)
            || !(1..=67_108_864).contains(&limits.max_response_bytes)
            || !(1..=4096).contains(&limits.max_active_reads)
            || limits.deadline.is_zero()
            || limits.deadline > Duration::from_secs(60)
            || limits.max_wait > limits.deadline
            || limits.poll_interval.is_zero()
            || limits.poll_interval > Duration::from_secs(1)
        {
            return Err(PublicationError::Invalid);
        }
        Ok(Self {
            store,
            limits,
            budget: Arc::new(tokio::sync::Semaphore::new(limits.max_active_reads)),
        })
    }
    fn resources(&self, mut resources: Vec<String>) -> Result<Vec<String>, PublicationError> {
        if resources.is_empty()
            || resources.len() > self.limits.max_resources
            || resources
                .iter()
                .any(|r| r.is_empty() || r.len() > 2048 || r.contains('\0'))
        {
            return Err(PublicationError::Invalid);
        }
        resources.sort();
        resources.dedup();
        Ok(resources)
    }
    async fn snapshot(&self, resources: &[String]) -> Result<ReadVersion, PublicationError> {
        let mut connection = self
            .store
            .pool
            .acquire()
            .await
            .map_err(|_| PublicationError::Unavailable)?;
        self.snapshot_in(&mut connection, resources).await
    }
    async fn snapshot_in(
        &self,
        connection: &mut PgConnection,
        resources: &[String],
    ) -> Result<ReadVersion, PublicationError> {
        // One statement gives versions, barriers and installation ownership from
        // one PostgreSQL snapshot; no unlocked check/read gap is trusted.
        let rows=sqlx::query("SELECT i.id,i.epoch,i.active_family,i.mode,coalesce(i.release_manifest->>'engine'='openmis-standalone/1' AND i.mode='read_only' AND NOT i.admission_open,false) AS standalone_reader,coalesce(v.version,0) AS version,EXISTS(SELECT 1 FROM openmis_control.publication_barrier b WHERE b.resource=q.resource) AS blocked FROM unnest($1::text[]) WITH ORDINALITY AS q(resource,ordinal) CROSS JOIN openmis_control.installation i LEFT JOIN openmis_control.publication_version v ON v.resource=q.resource WHERE i.singleton ORDER BY q.ordinal")
            .bind(resources).fetch_all(connection).await.map_err(|_|PublicationError::Unavailable)?;
        if rows.len() != resources.len()
            || rows.iter().any(|r| {
                r.get::<bool, _>("blocked")
                    || r.get::<&str, _>("active_family") != "openmis"
                    || !(r.get::<bool, _>("standalone_reader")
                        || matches!(r.get::<&str, _>("mode"), "enabled" | "blocked"))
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
    async fn wait_snapshot(&self, resources: &[String]) -> Result<ReadVersion, PublicationError> {
        let until = Instant::now() + self.limits.max_wait;
        loop {
            match self.snapshot(resources).await {
                Ok(version) => return Ok(version),
                Err(PublicationError::Unavailable) if Instant::now() < until => {
                    tokio::time::sleep_until(until.min(Instant::now() + self.limits.poll_interval))
                        .await
                }
                Err(error) => return Err(error),
            }
        }
    }
    async fn recheck(
        &self,
        resources: &[String],
        before: &ReadVersion,
    ) -> Result<(), PublicationError> {
        if &self.snapshot(resources).await? != before {
            return Err(PublicationError::Unavailable);
        }
        Ok(())
    }
    /// Callers first enforce nondisclosing access before entering a barrier wait.
    /// The callback rechecks current authorization and bounded native query sizes.
    /// Only the serialized, revalidated response is returned to the caller.
    /// Adapters must include direct resources and the affected query domains.
    pub async fn read_json<T: Serialize, F, Fut>(
        &self,
        _kind: ReadKind,
        resources: Vec<String>,
        read: F,
    ) -> Result<Vec<u8>, PublicationError>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<T, PublicationError>>,
    {
        let resources = self.resources(resources)?;
        let _budget = self
            .budget
            .clone()
            .try_acquire_owned()
            .map_err(|_| PublicationError::Capacity)?;
        let deadline = Instant::now() + self.limits.deadline;
        tokio::time::timeout_at(deadline, async {
            let before = self.wait_snapshot(&resources).await?;
            let value = read().await?;
            let mut buffer = BoundedJson {
                bytes: Vec::new(),
                limit: self.limits.max_response_bytes,
                exceeded: false,
            };
            serde_json::to_writer(&mut buffer, &value).map_err(|_| {
                if buffer.exceeded {
                    PublicationError::Capacity
                } else {
                    PublicationError::Invalid
                }
            })?;
            self.recheck(&resources, &before).await?;
            if Instant::now() >= deadline {
                return Err(PublicationError::Unavailable);
            }
            Ok(buffer.bytes)
        })
        .await
        .map_err(|_| PublicationError::Unavailable)?
    }
    /// Resolve authorized metadata and pin its exact committed inode before any
    /// bytes are exposed. A stream never reopens the logical path between chunks.
    pub async fn pin_download<F, Fut>(
        &self,
        resources: Vec<String>,
        files: &CommittedFiles,
        authorize: F,
    ) -> Result<PinnedDownload, PublicationError>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<FileSelection, PublicationError>>,
    {
        let resources = self.resources(resources)?;
        let _budget = self
            .budget
            .clone()
            .try_acquire_owned()
            .map_err(|_| PublicationError::Capacity)?;
        let deadline = Instant::now() + self.limits.deadline;
        tokio::time::timeout_at(deadline, async {
            let before = self.wait_snapshot(&resources).await?;
            let selection = authorize().await?;
            if before.installation != files.installation {
                return Err(PublicationError::Invalid);
            }
            let pinned = files.pin(selection).await?;
            self.recheck(&resources, &before).await?;
            if Instant::now() >= deadline {
                return Err(PublicationError::Unavailable);
            }
            Ok(pinned)
        })
        .await
        .map_err(|_| PublicationError::Unavailable)?
    }
}
struct BoundedJson {
    bytes: Vec<u8>,
    limit: usize,
    exceeded: bool,
}
impl Write for BoundedJson {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if bytes.len() > self.limit.saturating_sub(self.bytes.len()) {
            self.exceeded = true;
            return Err(std::io::Error::other("response capacity"));
        }
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
