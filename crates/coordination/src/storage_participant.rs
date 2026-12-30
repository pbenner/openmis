//! Durable POSIX participant. The storage broker owns these roots; normal mutation
//! workers receive neither native writable mounts nor arbitrary filesystem commands.
mod cleanup;
mod object_identity;
mod projection;
pub use cleanup::{CleanupCursor, CleanupPage};
pub use projection::AdmittedProjection;
mod transfers;
pub use object_identity::ObjectIdentity;
pub use transfers::{AssembledContent, StagedFile};
mod staged_tree;
pub use staged_tree::{StagedTree, StagedTreeEntry, TreePublication};
pub(crate) mod control;
mod copy;
pub(crate) mod filesystem;
mod inventory;
mod journal;
mod ordered;
pub use ordered::StorageTree;
pub(crate) use ordered::capture as capture_tree;
pub(crate) mod manifest;
use crate::{
    control::ControlStore,
    operation::{DecisionPermit, OperationError},
    participant::{ParticipantAdmission, ParticipantError, ParticipantRecord, ParticipantState},
};
use filesystem::Roots;
pub use inventory::StorageInventory;
use manifest::{Binding, Manifest, StorageAdmission};
pub use manifest::{StagedContent, StorageChange, StorageVersion};
use std::{fmt, io::Read, path::PathBuf, sync::Arc};

#[derive(Debug, Clone)]
pub struct StorageSettings {
    pub resource: String,
    pub installation: String,
    pub epoch: i64,
    pub committed_root: PathBuf,
    pub state_root: PathBuf,
    pub staging_root: PathBuf,
    pub max_file_bytes: u64,
    pub max_changes: usize,
    pub max_concurrency: usize,
    pub owner_uid: u32,
    pub owner_gid: u32,
    pub new_file_mode: u32,
    pub new_directory_mode: u32,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageError {
    Invalid,
    Unavailable,
    UnsafePath,
    UnsupportedLayout,
    Conflict,
    Capacity,
    StaleOwner,
    IntegrityIncident,
    Interrupted,
    Busy,
}
impl fmt::Display for StorageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Storage participant: {self:?}")
    }
}
impl std::error::Error for StorageError {}
impl From<OperationError> for StorageError {
    fn from(error: OperationError) -> Self {
        match error {
            OperationError::Invalid => Self::Invalid,
            OperationError::Capacity => Self::Capacity,
            OperationError::Conflict | OperationError::PreconditionFailed => Self::Conflict,
            OperationError::StaleOwner => Self::StaleOwner,
            _ => Self::Unavailable,
        }
    }
}
impl From<ParticipantError> for StorageError {
    fn from(error: ParticipantError) -> Self {
        match error {
            ParticipantError::Invalid => Self::Invalid,
            ParticipantError::Capacity => Self::Capacity,
            ParticipantError::Conflict => Self::Conflict,
            ParticipantError::StaleOwner => Self::StaleOwner,
            ParticipantError::IntegrityIncident | ParticipantError::WrongIdentity => {
                Self::IntegrityIncident
            }
            _ => Self::Unavailable,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoragePoint {
    JournalPrepared,
    BeforeImageMoved,
    AfterImagePublished,
    OutcomeRecorded,
    ArtifactRemoved,
    StepRecorded,
}
/// Optional trusted test/telemetry observer. It can interrupt work, never grant a
/// decision, ownership or successful resolution. No public API exposes this hook.
pub trait StorageObserver: Send + Sync {
    fn reached(&self, point: StoragePoint) -> Result<(), StorageError>;
}
#[derive(Clone)]
pub struct StorageParticipant {
    inner: Arc<Inner>,
}
struct Inner {
    store: ControlStore,
    settings: StorageSettings,
    roots: Roots,
    binding: Binding,
    budget: Arc<tokio::sync::Semaphore>,
    observer: Option<Arc<dyn StorageObserver>>,
}
impl StorageParticipant {
    /// Trusted finalizer check before receipt publication, including recovery
    /// when the participant already recorded resolution. No effects are replayed.
    pub async fn verify_publication(
        &self,
        operation_id: &str,
        epoch: i64,
        outcome: crate::operation::Outcome,
    ) -> Result<(), StorageError> {
        if epoch != self.epoch() {
            return Err(StorageError::StaleOwner);
        }
        self.inner
            .store
            .storage_resolution_owner(operation_id, epoch, outcome)
            .await?;
        let tickets = self.inner.store.participants(operation_id, epoch).await?;
        let ticket = tickets
            .into_iter()
            .find(|t| t.resource == self.resource())
            .ok_or(StorageError::Invalid)?;
        self.matches(&ticket)?;
        let expected = match outcome {
            crate::operation::Outcome::Commit => ParticipantState::Committed,
            crate::operation::Outcome::Abort => ParticipantState::Aborted,
        };
        if ticket.state != expected {
            return Err(StorageError::Conflict);
        }
        let manifest = self.inner.store.storage_intent(&ticket).await?;
        self.blocking(move |inner| {
            journal::verify_resolved(&inner.roots, &ticket, &manifest, outcome)
        })
        .await?;
        self.inner
            .store
            .storage_resolution_owner(operation_id, epoch, outcome)
            .await
    }
    pub fn installation(&self) -> &str {
        &self.inner.settings.installation
    }
    pub fn epoch(&self) -> i64 {
        self.inner.settings.epoch
    }
    pub fn max_file_bytes(&self) -> u64 {
        self.inner.settings.max_file_bytes
    }
    pub fn resource(&self) -> &str {
        &self.inner.settings.resource
    }
    pub(crate) async fn validate_recovery_abort(
        &self,
        ticket: &ParticipantRecord,
    ) -> Result<(), StorageError> {
        self.matches(ticket)?;
        if ticket.generation_epoch >= self.inner.settings.epoch {
            return Err(StorageError::StaleOwner);
        }
        self.inner
            .store
            .recovery_ownership(self.inner.settings.epoch)
            .await
            .map_err(|_| StorageError::StaleOwner)?;
        let manifest = self.inner.store.storage_intent(ticket).await?;
        let ticket = ticket.clone();
        self.blocking(move |inner| journal::recoverable_abort(&inner.roots, &ticket, &manifest))
            .await?;
        self.inner
            .store
            .recovery_ownership(self.inner.settings.epoch)
            .await
            .map_err(|_| StorageError::StaleOwner)?;
        Ok(())
    }
    pub async fn open(
        store: ControlStore,
        settings: StorageSettings,
        observer: Option<Arc<dyn StorageObserver>>,
    ) -> Result<Self, StorageError> {
        if settings.resource.is_empty()
            || settings.resource.len() > 128
            || !settings
                .resource
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.'))
            || settings.epoch <= 0
            || settings.installation.is_empty()
            || !(1..=1_099_511_627_776).contains(&settings.max_file_bytes)
            || !(1..=256).contains(&settings.max_changes)
            || !(1..=64).contains(&settings.max_concurrency)
            || settings.owner_uid != rustix::process::geteuid().as_raw()
            || settings.new_file_mode & !0o777 != 0
            || settings.new_directory_mode & !0o777 != 0
            || settings.new_file_mode & 0o400 == 0
            || settings.new_directory_mode & 0o700 != 0o700
        {
            return Err(StorageError::Invalid);
        }
        let config = settings.clone();
        let roots = tokio::task::spawn_blocking(move || Roots::open(&config))
            .await
            .map_err(|_| StorageError::Unavailable)??;
        let binding = roots.binding(&settings.resource, &settings.installation);
        store.bind_storage(&binding, settings.epoch).await?;
        let budget = Arc::new(tokio::sync::Semaphore::new(settings.max_concurrency));
        Ok(Self {
            inner: Arc::new(Inner {
                store,
                settings,
                roots,
                binding,
                budget,
                observer,
            }),
        })
    }
    async fn blocking<T: Send + 'static>(
        &self,
        work: impl FnOnce(Arc<Inner>) -> Result<T, StorageError> + Send + 'static,
    ) -> Result<T, StorageError> {
        let permit = self
            .inner
            .budget
            .clone()
            .try_acquire_owned()
            .map_err(|_| StorageError::Busy)?;
        let inner = self.inner.clone();
        // The blocking task owns its budget and filesystem lease even if the async
        // caller disconnects. Cancellation cannot release an in-flight write's lock.
        tokio::task::spawn_blocking(move || {
            let _budget = permit;
            work(inner)
        })
        .await
        .map_err(|_| StorageError::Unavailable)?
    }
    pub async fn inspect(&self, path: &str) -> Result<Option<StorageVersion>, StorageError> {
        let path = manifest::path(path)?;
        self.blocking(move |inner| {
            inner
                .roots
                .native
                .version(&path, true, inner.settings.max_file_bytes)
        })
        .await
    }
    pub async fn stage<R: Read + Send + 'static>(
        &self,
        reader: R,
    ) -> Result<StagedContent, StorageError> {
        self.inner
            .store
            .storage_owner(&self.inner.binding, self.inner.settings.epoch, false)
            .await?;
        let id = self.inner.store.storage_token().await?;
        self.blocking(move |inner| inner.roots.stage_file(&id, reader, &inner.settings))
            .await
    }
    pub async fn admission(
        &self,
        changes: Vec<StorageChange>,
    ) -> Result<ParticipantAdmission, StorageError> {
        self.inner
            .store
            .storage_owner(&self.inner.binding, self.inner.settings.epoch, false)
            .await?;
        if changes.is_empty() || changes.len() > self.inner.settings.max_changes {
            return Err(StorageError::Invalid);
        }
        let mut directory_ids = Vec::new();
        for change in &changes {
            if matches!(change, StorageChange::MakeDirectory { .. }) {
                directory_ids.push(self.inner.store.storage_token().await?);
            }
        }
        let (manifest, leases) = self
            .blocking(move |inner| {
                let leases = inner.roots.leases(&manifest::input_claims(&changes)?)?;
                let manifest =
                    Manifest::build(&inner.roots, &inner.settings, changes, directory_ids)?;
                Ok((manifest, leases))
            })
            .await?;
        Ok(ParticipantAdmission {
            resource: self.inner.settings.resource.clone(),
            postgres: None,
            storage: Some(StorageAdmission {
                binding: self.inner.binding.clone(),
                manifest,
                _leases: Arc::new(leases),
            }),
        })
    }
    fn matches(&self, ticket: &ParticipantRecord) -> Result<(), StorageError> {
        if ticket.kind != "storage"
            || ticket.resource != self.inner.settings.resource
            || ticket.storage_identity.as_ref()
                != Some(
                    &serde_json::to_value(&self.inner.binding)
                        .map_err(|_| StorageError::Invalid)?,
                )
        {
            return Err(StorageError::IntegrityIncident);
        }
        Ok(())
    }
    pub async fn prepare(&self, ticket: &ParticipantRecord) -> Result<(), StorageError> {
        self.matches(ticket)?;
        if ticket.generation_epoch != self.inner.settings.epoch {
            return Err(StorageError::StaleOwner);
        }
        let manifest = self.inner.store.storage_intent(ticket).await?;
        self.inner.store.start_storage_preparation(ticket).await?;
        let ticket = ticket.clone();
        let recorded = ticket.clone();
        let runtime = tokio::runtime::Handle::current();
        self.blocking(move |inner| {
            let guard = || {
                runtime.block_on(inner.store.storage_owner(
                    &inner.binding,
                    inner.settings.epoch,
                    false,
                ))
            };
            journal::prepare(
                &inner.roots,
                &recorded,
                &manifest,
                inner.observer.as_deref(),
                guard,
            )
        })
        .await?;
        self.inner
            .store
            .note_prepared(&ticket, "storage-journal-prepared")
            .await?;
        Ok(())
    }
    pub async fn resolve(
        &self,
        permit: &DecisionPermit,
        ticket: &ParticipantRecord,
    ) -> Result<(), StorageError> {
        self.matches(ticket)?;
        if permit.epoch != self.inner.settings.epoch {
            return Err(StorageError::StaleOwner);
        }
        let actual = self.inner.store.resolution_record(permit, ticket).await?;
        if matches!(
            actual.state,
            ParticipantState::Committed | ParticipantState::Aborted
        ) {
            let expected = match permit.outcome {
                crate::operation::Outcome::Commit => ParticipantState::Committed,
                crate::operation::Outcome::Abort => ParticipantState::Aborted,
            };
            return if actual.state == expected {
                Ok(())
            } else {
                Err(StorageError::IntegrityIncident)
            };
        }
        let manifest = self.inner.store.storage_intent(&actual).await?;
        let runtime = tokio::runtime::Handle::current();
        let outcome = permit.outcome;
        let epoch = permit.epoch;
        let ticket = actual.clone();
        self.blocking(move |inner| {
            let guard = || {
                runtime.block_on(inner.store.storage_resolution_owner(
                    &ticket.operation_id,
                    epoch,
                    outcome,
                ))
            };
            journal::resolve(
                &inner.roots,
                &ticket,
                &manifest,
                outcome,
                inner.observer.as_deref(),
                guard,
            )
        })
        .await?;
        self.inner
            .store
            .note_resolved(permit, &actual, "storage-outcome-verified")
            .await?;
        Ok(())
    }
}
