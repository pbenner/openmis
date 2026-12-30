//! Immutable UI intents keep the observed revision and exact retry payload together.
use crate::transport::{Client, UiError};
use openmis_contracts::{dto, values::Presence};

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Directory(dto::CreateDirectoryRequest),
    Annotate {
        file: dto::EntityFile,
        input: dto::UpdateEntityFileRequest,
    },
    Move {
        file: dto::EntityFile,
        input: dto::MoveCopyFileRequest,
        copy: bool,
    },
    Trash(dto::EntityFile),
    Restore {
        file: dto::EntityFile,
        input: dto::RestoreFileRequest,
    },
    Purge(dto::EntityFile),
    Snapshot {
        owner: dto::EntityRef,
        revision: String,
        input: dto::CreateSnapshotRequest,
    },
    RetireSnapshot(dto::Snapshot),
}
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    File(dto::EntityFile),
    Snapshot(dto::Snapshot),
    Deleted(dto::DeletionResult),
}
impl Command {
    pub fn operation(&self) -> &'static str {
        match self {
            Self::Directory(_) => "create_directory",
            Self::Annotate { .. } => "update_entity_file",
            Self::Move { copy: false, .. } => "move_entity_file",
            Self::Move { copy: true, .. } => "copy_entity_file",
            Self::Trash(_) => "trash_entity_file",
            Self::Restore { .. } => "restore_entity_file",
            Self::Purge(_) => "purge_entity_file",
            Self::Snapshot { .. } => "create_snapshot",
            Self::RetireSnapshot(_) => "delete_snapshot",
        }
    }
    pub async fn send(&self, client: &Client, key: &str) -> Result<dto::Operation, UiError> {
        match self {
            Self::Directory(input) => client.create_directory(key, input).await,
            Self::Annotate { file, input } => {
                client
                    .update_entity_file(&file.id.0, key, &file.revision.0, input)
                    .await
            }
            Self::Move {
                file,
                input,
                copy: false,
            } => {
                client
                    .move_entity_file(&file.id.0, key, &file.revision.0, input)
                    .await
            }
            Self::Move {
                file,
                input,
                copy: true,
            } => {
                client
                    .copy_entity_file(&file.id.0, key, &file.revision.0, input)
                    .await
            }
            Self::Trash(file) => {
                client
                    .trash_entity_file(&file.id.0, key, &file.revision.0)
                    .await
            }
            Self::Restore { file, input } => {
                client
                    .restore_entity_file(&file.id.0, key, &file.revision.0, input)
                    .await
            }
            Self::Purge(file) => {
                client
                    .purge_entity_file(&file.id.0, key, &file.revision.0)
                    .await
            }
            Self::Snapshot {
                owner,
                revision,
                input,
            } => client.create_snapshot(owner, key, revision, input).await,
            Self::RetireSnapshot(snapshot) => {
                client
                    .delete_snapshot(&snapshot.id.0, key, &snapshot.revision.0)
                    .await
            }
        }
    }
    pub fn accepted(&self, operation: &dto::Operation) -> Option<Outcome> {
        if operation.operation_id != self.operation()
            || operation.state != dto::OperationState::Completed
        {
            return None;
        }
        match (&operation.result, self) {
            (Presence::Present(dto::OperationResult::EntityFile { value }), command)
                if command.matches_file(value) =>
            {
                Some(Outcome::File((**value).clone()))
            }
            (
                Presence::Present(dto::OperationResult::Snapshot { value }),
                Self::Snapshot { owner, input, .. },
            ) if value.owner == *owner && value.label == input.label => {
                Some(Outcome::Snapshot((**value).clone()))
            }
            (
                Presence::Present(dto::OperationResult::Deletion { value }),
                Self::RetireSnapshot(snapshot),
            ) if value.target_type == "snapshot"
                && value.target_id == snapshot.id
                && !value.purged =>
            {
                Some(Outcome::Deleted((**value).clone()))
            }
            (Presence::Present(dto::OperationResult::Deletion { value }), Self::Purge(file))
                if value.target_type == "entity_file"
                    && value.target_id == file.id
                    && value.purged =>
            {
                Some(Outcome::Deleted((**value).clone()))
            }
            _ => None,
        }
    }
    fn matches_file(&self, value: &dto::EntityFile) -> bool {
        use dto::{
            EntityFileKind::Directory,
            EntityFileState::{Active, Trashed},
        };
        match self {
            Self::Directory(input) => {
                value.owner == input.owner
                    && value.parent_id == input.parent_id
                    && value.name == input.name
                    && value.kind == Directory
                    && value.state == Active
            }
            Self::Annotate { file, input } => {
                value.id == file.id
                    && value.owner == file.owner
                    && value.kind == file.kind
                    && value.state == file.state
                    && value.version == file.version
                    && match &input.description {
                        Presence::Missing => true,
                        Presence::Present(v) => value.description == Presence::Present(v.clone()),
                    }
                    && match &input.metadata {
                        Presence::Missing => true,
                        Presence::Present(v) => value.metadata == Presence::Present(v.clone()),
                    }
            }
            Self::Move { file, input, copy } => {
                value.owner == input.destination_owner
                    && value.parent_id == input.destination_parent_id
                    && value.kind == file.kind
                    && value.state == Active
                    && value.name
                        == match &input.name {
                            Presence::Present(name) => name,
                            Presence::Missing => &file.name,
                        }
                        .as_str()
                    && if *copy {
                        value.id != file.id
                    } else {
                        file.kind == Directory || value.id == file.id
                    }
            }
            // Native directory merges may return the surviving destination identity.
            Self::Trash(file) => {
                value.owner == file.owner
                    && value.kind == file.kind
                    && value.state == Trashed
                    && (file.kind == Directory || value.id == file.id)
            }
            Self::Restore { file, input } => {
                value.owner == file.owner
                    && value.kind == file.kind
                    && value.state == Active
                    && (file.kind == Directory || value.id == file.id)
                    && match &input.destination_parent_id {
                        Presence::Missing => true,
                        Presence::Present(parent) => value.parent_id == *parent,
                    }
                    && match &input.name {
                        Presence::Missing => true,
                        Presence::Present(name) => value.name == *name,
                    }
            }
            _ => false,
        }
    }
    pub fn message(&self) -> &'static str {
        match self {
            Self::Directory(_) => "Directory created.",
            Self::Annotate { .. } => "OpenMIS file annotations saved.",
            Self::Move { copy: false, .. } => "Content moved.",
            Self::Move { copy: true, .. } => "Content copied.",
            Self::Trash(_) => "Content moved to trash.",
            Self::Restore { .. } => "Content restored.",
            Self::Purge(_) => "Trashed content permanently deleted.",
            Self::Snapshot { .. } => "Snapshot created.",
            Self::RetireSnapshot(_) => "Snapshot group removed. Retained file versions were kept.",
        }
    }
}
