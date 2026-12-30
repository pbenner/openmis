//! Read-only admission visibility. The worker repeats write authorization and
//! revision checks under native locks; API replicas never stage filesystem data.
use super::{
    file_commands::{FileCommand, RestoreParent},
    files::AfsReadServices,
};
use openmis_compatibility::openbis_7_0::{
    records::{RecordKind, record_resource},
    storage::StorageError,
};
use openmis_coordination::{control::ControlStore, file_extensions::OwnerRef};
use openmis_domain::{entities::mutations::RecordClass, files::Owner};
use std::{sync::Arc, time::Duration};

pub struct FileSubmissionServices {
    control: ControlStore,
    reads: Arc<AfsReadServices>,
    budget: tokio::sync::Semaphore,
    deadline: Duration,
}
impl FileSubmissionServices {
    pub fn new(
        control: ControlStore,
        reads: Arc<AfsReadServices>,
        max_concurrent: usize,
        deadline: Duration,
    ) -> Result<Self, StorageError> {
        if !(1..=128).contains(&max_concurrent)
            || deadline.is_zero()
            || deadline > Duration::from_secs(60)
        {
            return Err(StorageError::InvalidConfiguration);
        }
        Ok(Self {
            control,
            reads,
            budget: tokio::sync::Semaphore::new(max_concurrent),
            deadline,
        })
    }
    pub async fn targets(
        &self,
        actor: &str,
        now: i64,
        command: &FileCommand,
    ) -> Result<Vec<String>, StorageError> {
        let _slot = self
            .budget
            .try_acquire()
            .map_err(|_| StorageError::Capacity)?;
        tokio::time::timeout(self.deadline, self.targets_inner(actor, now, command))
            .await
            .map_err(|_| StorageError::Unavailable)?
    }
    async fn targets_inner(
        &self,
        actor: &str,
        now: i64,
        command: &FileCommand,
    ) -> Result<Vec<String>, StorageError> {
        let mut owners = Vec::new();
        let mut parents: Vec<(Option<OwnerRef>, &str)> = Vec::new();
        match command {
            FileCommand::Directory {
                owner, parent_id, ..
            } => {
                owners.push(owner.clone());
                if let Some(id) = parent_id {
                    parents.push((Some(owner.clone()), id));
                }
            }
            FileCommand::Snapshot { owner, .. } => owners.push(owner.clone()),
            FileCommand::DeleteSnapshot(source) => {
                owners.push(
                    self.control
                        .file_snapshot(&source.id)
                        .await
                        .map_err(|_| StorageError::Unavailable)?
                        .ok_or(StorageError::NotFound)?
                        .manifest
                        .owner,
                );
            }
            command => {
                let source = match command {
                    FileCommand::Annotation { source, .. }
                    | FileCommand::Move { source, .. }
                    | FileCommand::Copy { source, .. }
                    | FileCommand::Restore { source, .. }
                    | FileCommand::Trash(source)
                    | FileCommand::Purge(source) => source,
                    _ => return Err(StorageError::InvalidPath),
                };
                let selected = self.reads.describe(actor, now, &source.id).await?;
                let owner = selected.entry.binding.owner;
                if let FileCommand::Restore {
                    parent: RestoreParent::Directory(id),
                    ..
                } = command
                {
                    parents.push((Some(owner.clone()), id));
                }
                owners.push(owner);
                if let FileCommand::Move { destination, .. }
                | FileCommand::Copy { destination, .. } = command
                {
                    owners.push(destination.owner.clone());
                    if let Some(id) = &destination.parent_id {
                        parents.push((Some(destination.owner.clone()), id));
                    }
                }
            }
        }
        for (owner, id) in parents {
            let selected = self.reads.describe(actor, now, id).await?;
            if !selected.entry.version.is_directory()
                || owner.as_ref() != Some(&selected.entry.binding.owner)
            {
                return Err(StorageError::NotFound);
            }
        }
        let mut targets = Vec::new();
        for owner in owners {
            let (kind, record) = match owner.kind.as_str() {
                "objects" => (RecordClass::Object, RecordKind::Objects),
                "collections" => (RecordClass::Collection, RecordKind::Collections),
                _ => return Err(StorageError::InvalidPath),
            };
            self.reads
                .owner_view(
                    actor,
                    now,
                    &Owner {
                        kind,
                        id: owner.id.clone(),
                    },
                )
                .await?;
            targets.push(record_resource(record, &owner.id));
        }
        targets.sort();
        targets.dedup();
        Ok(targets)
    }
}
