//! Strict interpretation of durable mutable-file requests. These values identify
//! logical resources only; authorization and physical placement remain worker work.
#[cfg(test)]
mod tests;
use openmis_compatibility::openbis_7_0::afs::validate_destination;
use openmis_contracts::{
    Wire, dto,
    values::{Nullable, Presence},
};
use openmis_coordination::{
    coordinator::CoordinatorError,
    file_extensions::{AnnotationContent, OwnerRef},
    operation::OperationRequest,
};
use openmis_domain::files::LogicalPath;
use serde_json::Value;

pub struct Selected {
    pub id: String,
    pub revision: String,
}
pub struct Destination {
    pub owner: OwnerRef,
    pub parent_id: Option<String>,
    pub name: Option<String>,
}
pub struct AnnotationPatch {
    pub description: Option<String>,
    pub metadata: Option<Value>,
}
pub enum RestoreParent {
    Original,
    Root,
    Directory(String),
}
pub enum FileCommand {
    Directory {
        owner: OwnerRef,
        parent_id: Option<String>,
        name: String,
    },
    Annotation {
        source: Selected,
        patch: AnnotationPatch,
    },
    Move {
        source: Selected,
        destination: Destination,
    },
    Copy {
        source: Selected,
        destination: Destination,
    },
    Trash(Selected),
    Restore {
        source: Selected,
        parent: RestoreParent,
        name: Option<String>,
    },
    Purge(Selected),
    Snapshot {
        owner: OwnerRef,
        revision: String,
        label: String,
    },
    DeleteSnapshot(Selected),
}
fn id(value: &str) -> Result<(), CoordinatorError> {
    if value.is_empty() || value.len() > 512 || value.chars().any(char::is_control) {
        Err(CoordinatorError::Invalid)
    } else {
        Ok(())
    }
}
fn owner(value: dto::EntityRef) -> Result<OwnerRef, CoordinatorError> {
    id(&value.id.0)?;
    let kind = match value.kind {
        dto::EntityKind::Objects => "objects",
        dto::EntityKind::Collections => "collections",
        _ => return Err(CoordinatorError::Invalid),
    };
    Ok(OwnerRef {
        kind: kind.into(),
        id: value.id.0,
    })
}
pub fn owner_target(target: &str) -> Result<OwnerRef, CoordinatorError> {
    let mut parts = target.splitn(4, ':');
    if parts.next() != Some("afs-owner") {
        return Err(CoordinatorError::Invalid);
    }
    let kind = parts.next().ok_or(CoordinatorError::Invalid)?;
    let length = parts.next().ok_or(CoordinatorError::Invalid)?;
    let value = parts.next().ok_or(CoordinatorError::Invalid)?;
    id(value)?;
    if !matches!(kind, "objects" | "collections") || length != value.len().to_string() {
        return Err(CoordinatorError::Invalid);
    }
    Ok(OwnerRef {
        kind: kind.into(),
        id: value.into(),
    })
}
fn payload<T: Wire>(request: &OperationRequest) -> Result<T, CoordinatorError> {
    T::from_json(&request.identity.payload.to_string()).map_err(|_| CoordinatorError::Invalid)
}
fn revision(request: &OperationRequest) -> Result<String, CoordinatorError> {
    let expected = request
        .identity
        .preconditions
        .get(&request.identity.target)
        .ok_or(CoordinatorError::Precondition)?;
    if request.identity.preconditions.len() != 1
        || expected.is_empty()
        || expected.len() > 256
        || expected.chars().any(char::is_control)
    {
        return Err(CoordinatorError::Precondition);
    }
    Ok(expected.clone())
}
fn selected(request: &OperationRequest, prefix: &str) -> Result<Selected, CoordinatorError> {
    let value = request
        .identity
        .target
        .strip_prefix(prefix)
        .ok_or(CoordinatorError::Invalid)?;
    id(value)?;
    Ok(Selected {
        id: value.into(),
        revision: revision(request)?,
    })
}
fn parent(value: Nullable<dto::Id>) -> Result<Option<String>, CoordinatorError> {
    match value {
        Nullable::Null => Ok(None),
        Nullable::Value(value) => {
            id(&value.0)?;
            Ok(Some(value.0))
        }
    }
}
fn name(value: String) -> Result<String, CoordinatorError> {
    let path = LogicalPath::parse("/")
        .and_then(|root| root.join(&value))
        .map_err(|_| CoordinatorError::Invalid)?;
    validate_destination(&path).map_err(|_| CoordinatorError::Invalid)?;
    Ok(value)
}
fn optional_name(value: Presence<String>) -> Result<Option<String>, CoordinatorError> {
    match value {
        Presence::Missing => Ok(None),
        Presence::Present(value) => name(value).map(Some),
    }
}
fn empty(request: &OperationRequest) -> Result<(), CoordinatorError> {
    if request
        .identity
        .payload
        .as_object()
        .is_some_and(|v| v.is_empty())
    {
        Ok(())
    } else {
        Err(CoordinatorError::Invalid)
    }
}
impl FileCommand {
    pub fn parse(request: &OperationRequest) -> Result<Self, CoordinatorError> {
        match request.identity.operation_id.as_str() {
            "create_directory" => {
                let input: dto::CreateDirectoryRequest = payload(request)?;
                let owner = owner(input.owner)?;
                if request.identity.target != owner.scope()
                    || !request.identity.preconditions.is_empty()
                {
                    return Err(CoordinatorError::Invalid);
                }
                Ok(Self::Directory {
                    owner,
                    parent_id: parent(input.parent_id)?,
                    name: name(input.name)?,
                })
            }
            "update_entity_file" => {
                let input: dto::UpdateEntityFileRequest = payload(request)?;
                let description = match input.description {
                    Presence::Missing => None,
                    Presence::Present(v) => Some(v),
                };
                let metadata = match input.metadata {
                    Presence::Missing => None,
                    Presence::Present(v) => Some(
                        serde_json::from_str::<Value>(&v.0)
                            .map_err(|_| CoordinatorError::Invalid)?,
                    ),
                };
                if description.is_none() && metadata.is_none() {
                    return Err(CoordinatorError::Invalid);
                }
                AnnotationContent {
                    description: description.clone().unwrap_or_default(),
                    metadata: metadata.clone().unwrap_or_else(|| serde_json::json!({})),
                }
                .validate()
                .map_err(|_| CoordinatorError::Invalid)?;
                Ok(Self::Annotation {
                    source: selected(request, "entity-file:")?,
                    patch: AnnotationPatch {
                        description,
                        metadata,
                    },
                })
            }
            "move_entity_file" | "copy_entity_file" => {
                let input: dto::MoveCopyFileRequest = payload(request)?;
                let source = selected(request, "entity-file:")?;
                let destination = Destination {
                    owner: owner(input.destination_owner)?,
                    parent_id: parent(input.destination_parent_id)?,
                    name: optional_name(input.name)?,
                };
                Ok(if request.identity.operation_id == "move_entity_file" {
                    Self::Move {
                        source,
                        destination,
                    }
                } else {
                    Self::Copy {
                        source,
                        destination,
                    }
                })
            }
            "trash_entity_file" | "purge_entity_file" => {
                empty(request)?;
                let source = selected(request, "entity-file:")?;
                Ok(if request.identity.operation_id == "trash_entity_file" {
                    Self::Trash(source)
                } else {
                    Self::Purge(source)
                })
            }
            "restore_entity_file" => {
                let input: dto::RestoreFileRequest = payload(request)?;
                let parent = match input.destination_parent_id {
                    Presence::Missing => RestoreParent::Original,
                    Presence::Present(value) => match parent(value)? {
                        None => RestoreParent::Root,
                        Some(id) => RestoreParent::Directory(id),
                    },
                };
                Ok(Self::Restore {
                    source: selected(request, "entity-file:")?,
                    parent,
                    name: optional_name(input.name)?,
                })
            }
            "create_snapshot" => {
                let input: dto::CreateSnapshotRequest = payload(request)?;
                id(&input.label)?;
                Ok(Self::Snapshot {
                    owner: owner_target(&request.identity.target)?,
                    revision: revision(request)?,
                    label: input.label,
                })
            }
            "delete_snapshot" => {
                empty(request)?;
                Ok(Self::DeleteSnapshot(selected(request, "snapshot:")?))
            }
            _ => Err(CoordinatorError::Invalid),
        }
    }
}
