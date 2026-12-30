//! Typed request interpretation for the pinned native worker. Native definitions
//! determine storage types; the versioned writers still validate under locks.
mod entities;
#[cfg(test)]
mod tests;
use super::input;
use openmis_compatibility::openbis_7_0::{
    lifecycle::LifecycleCommand,
    mutations::{Metadata, MutationError, OrganizationCommand, ResearchCreation, ResearchUpdate},
    records::{CanonicalRecord, RecordKind},
    relations::{NativeRelationKey, RelationCommand},
};
use openmis_contracts::{
    Wire, dto,
    values::{Nullable, Presence, StrongEtag},
};
use openmis_coordination::operation::OperationRequest;
use openmis_domain::{
    entities::{lifecycle::DeletionReason, values::Properties},
    metadata::definitions::{EntityKind, EntityType},
    relations::{Endpoint, RelationInput, RelationKind},
};
use std::collections::BTreeMap;

pub enum Command {
    Organization(OrganizationCommand),
    Create(ResearchCreation),
    Update(ResearchUpdate),
    Relation(RelationCommand),
    Lifecycle(LifecycleCommand),
}
pub struct EntityTarget {
    pub kind: RecordKind,
    pub id: Option<String>,
}
pub fn kind(value: &str) -> Result<RecordKind, MutationError> {
    match value {
        "spaces" => Ok(RecordKind::Spaces),
        "projects" => Ok(RecordKind::Projects),
        "collections" => Ok(RecordKind::Collections),
        "objects" => Ok(RecordKind::Objects),
        "datasets" => Ok(RecordKind::Datasets),
        _ => Err(MutationError::Invalid),
    }
}
pub fn target(request: &OperationRequest) -> Result<Option<EntityTarget>, MutationError> {
    if matches!(
        request.identity.operation_id.as_str(),
        "create_relation" | "delete_relation"
    ) {
        return Ok(None);
    }
    if request.identity.operation_id == "create_entity" {
        return Ok(Some(EntityTarget {
            kind: kind(
                request
                    .identity
                    .target
                    .strip_prefix("records:")
                    .ok_or(MutationError::Invalid)?,
            )?,
            id: None,
        }));
    }
    let mut parts = request.identity.target.splitn(4, ':');
    if parts.next() != Some("record") {
        return Err(MutationError::Invalid);
    }
    let kind = kind(parts.next().ok_or(MutationError::Invalid)?)?;
    let size = parts.next().ok_or(MutationError::Invalid)?;
    let id = parts.next().ok_or(MutationError::Invalid)?;
    if id.is_empty() || id.len() > 512 || id.contains('\0') || size != id.len().to_string() {
        return Err(MutationError::Invalid);
    }
    Ok(Some(EntityTarget {
        kind,
        id: Some(id.into()),
    }))
}
fn payload<T: Wire>(request: &OperationRequest) -> Result<T, MutationError> {
    T::from_json(&request.identity.payload.to_string()).map_err(|_| MutationError::Invalid)
}
fn expected(request: &OperationRequest) -> Result<String, MutationError> {
    if request.identity.preconditions.len() != 1 {
        return Err(MutationError::Precondition);
    }
    let revision = StrongEtag::parse(
        request
            .identity
            .preconditions
            .get("if-match")
            .ok_or(MutationError::Precondition)?,
    )
    .map_err(|_| MutationError::Precondition)?;
    if revision.revision().is_empty() || revision.revision().len() > 256 {
        return Err(MutationError::Precondition);
    }
    Ok(revision.revision().into())
}
pub fn metadata_kind(kind: RecordKind) -> Result<EntityKind, MutationError> {
    match kind {
        RecordKind::Collections => Ok(EntityKind::Collection),
        RecordKind::Objects => Ok(EntityKind::Object),
        RecordKind::Datasets => Ok(EntityKind::Dataset),
        _ => Err(MutationError::Invalid),
    }
}
pub fn current_type(record: &CanonicalRecord) -> Option<&str> {
    match record {
        CanonicalRecord::Collection(r) => Some(&r.entity.type_code),
        CanonicalRecord::Object(r) => Some(&r.entity.type_code),
        CanonicalRecord::Dataset(r) => Some(&r.entity.type_code),
        _ => None,
    }
}
fn option<T>(value: Presence<T>) -> Option<T> {
    match value {
        Presence::Missing => None,
        Presence::Present(v) => Some(v),
    }
}
fn nullable<T>(value: Nullable<T>) -> Option<T> {
    match value {
        Nullable::Null => None,
        Nullable::Value(v) => Some(v),
    }
}
fn metadata(value: Option<dto::JsonText>) -> Result<Option<Metadata>, MutationError> {
    value
        .map(|v| serde_json::from_str(&v.0).map_err(|_| MutationError::Invalid))
        .transpose()
}
pub(super) fn properties(
    value: Option<dto::Properties>,
    definition: &EntityType,
) -> Result<BTreeMap<String, Option<openmis_domain::entities::values::PropertyValue>>, MutationError>
{
    value
        .map_or_else(BTreeMap::new, |v| v.0)
        .into_iter()
        .map(|(code, value)| {
            let assignment = definition
                .assignments
                .iter()
                .find(|a| a.definition.code == code)
                .ok_or(MutationError::Invalid)?;
            Ok((
                code,
                match value {
                    Nullable::Null => None,
                    Nullable::Value(v) => Some(input::property(
                        &v,
                        &assignment.definition.datatype,
                        assignment.definition.multivalued,
                    )?),
                },
            ))
        })
        .collect()
}
fn endpoint(value: dto::EntityRef) -> Result<Endpoint, MutationError> {
    let kind = match value.kind {
        dto::EntityKind::Collections => EntityKind::Collection,
        dto::EntityKind::Objects => EntityKind::Object,
        dto::EntityKind::Datasets => EntityKind::Dataset,
        _ => return Err(MutationError::Invalid),
    };
    Ok(Endpoint {
        kind,
        id: value.id.0,
    })
}
pub fn decode(
    request: &OperationRequest,
    current: Option<&CanonicalRecord>,
    definition: Option<&EntityType>,
    datastore: Option<&str>,
) -> Result<Command, MutationError> {
    // Independent worker guard: a durable request must not lose guided intent
    // even when it did not arrive through the current HTTP admission boundary.
    if matches!(
        request.identity.operation_id.as_str(),
        "create_entity" | "update_entity"
    ) && request.identity.payload.get("process_context").is_some()
    {
        return Err(MutationError::Unsupported);
    }
    match request.identity.operation_id.as_str() {
        "create_entity" => {
            if !request.identity.preconditions.is_empty() {
                return Err(MutationError::Invalid);
            }
            entities::create(
                target(request)?.ok_or(MutationError::Invalid)?.kind,
                payload(request)?,
                definition,
                datastore,
            )
        }
        "update_entity" => {
            let target = target(request)?.ok_or(MutationError::Invalid)?;
            let id = target.id.ok_or(MutationError::Invalid)?;
            let current = current.ok_or(MutationError::NotFound)?;
            if current.id() != id {
                return Err(MutationError::Changed);
            }
            entities::update(
                target.kind,
                id,
                expected(request)?,
                payload(request)?,
                current,
                definition,
            )
        }
        "delete_entity" | "restore_entity" | "change_entity_lifecycle" => {
            let target = target(request)?.ok_or(MutationError::Invalid)?;
            let id = target.id.ok_or(MutationError::Invalid)?;
            let revision = expected(request)?;
            let command = match request.identity.operation_id.as_str() {
                "delete_entity" => {
                    if request.identity.payload != serde_json::json!({}) {
                        return Err(MutationError::Invalid);
                    }
                    LifecycleCommand::Delete {
                        kind: target.kind,
                        id,
                        expected_revision: revision,
                        reason: DeletionReason::parse(Some(String::new()))
                            .map_err(|_| MutationError::Invalid)?,
                    }
                }
                "restore_entity" => {
                    let input: dto::RestoreEntityRequest = payload(request)?;
                    if !input.placement.is_missing() {
                        return Err(MutationError::Unsupported);
                    }
                    LifecycleCommand::Restore {
                        kind: target.kind,
                        id,
                        expected_revision: revision,
                    }
                }
                _ => {
                    if target.kind != RecordKind::Datasets {
                        return Err(MutationError::Unsupported);
                    }
                    let input: dto::LifecycleRequest = payload(request)?;
                    match input.action {
                        dto::LifecycleRequestAction::Archive => LifecycleCommand::Archive {
                            id,
                            expected_revision: revision,
                        },
                        dto::LifecycleRequestAction::Unarchive => LifecycleCommand::Unarchive {
                            id,
                            expected_revision: revision,
                        },
                    }
                }
            };
            Ok(Command::Lifecycle(command))
        }
        "create_relation" => {
            if request.identity.target != "relations" || !request.identity.preconditions.is_empty()
            {
                return Err(MutationError::Invalid);
            }
            let input: dto::CreateRelationRequest = payload(request)?;
            Ok(Command::Relation(RelationCommand::Create(RelationInput {
                kind: match input.kind {
                    dto::RelationKind::SemanticReference => RelationKind::SemanticReference,
                    dto::RelationKind::ParentChild => RelationKind::ParentChild,
                },
                source: endpoint(input.source)?,
                target: endpoint(input.target)?,
                property_code: option(input.property_code),
            })))
        }
        "delete_relation" => {
            if request.identity.payload != serde_json::json!({}) {
                return Err(MutationError::Invalid);
            }
            let id = request
                .identity
                .target
                .strip_prefix("relation:")
                .ok_or(MutationError::Invalid)?;
            NativeRelationKey::parse(id).map_err(|_| MutationError::Invalid)?;
            Ok(Command::Relation(RelationCommand::Remove {
                id: id.into(),
                expected_revision: expected(request)?,
            }))
        }
        _ => Err(MutationError::Unsupported),
    }
}
