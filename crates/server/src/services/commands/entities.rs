use super::*;
use openmis_compatibility::openbis_7_0::mutations::{
    CreatePlacement, CreationKind, DatasetOwner, Movement,
};
fn parent(value: dto::Placement, kind: dto::PlacementKind) -> Result<String, MutationError> {
    if value.kind != kind {
        return Err(MutationError::Invalid);
    }
    option(value.parent_id)
        .map(|id| id.0)
        .ok_or(MutationError::Invalid)
}
fn object_placement(value: dto::Placement) -> Result<CreatePlacement, MutationError> {
    Ok(match value.kind {
        dto::PlacementKind::Shared => {
            if !value.parent_id.is_missing() {
                return Err(MutationError::Invalid);
            }
            CreatePlacement::Shared
        }
        dto::PlacementKind::Space => {
            CreatePlacement::Space(parent(value, dto::PlacementKind::Space)?)
        }
        dto::PlacementKind::Project => {
            CreatePlacement::Project(parent(value, dto::PlacementKind::Project)?)
        }
        dto::PlacementKind::Collection => {
            CreatePlacement::Collection(parent(value, dto::PlacementKind::Collection)?)
        }
        dto::PlacementKind::Object => return Err(MutationError::Invalid),
    })
}
fn owner(value: dto::Placement) -> Result<DatasetOwner, MutationError> {
    match value.kind {
        dto::PlacementKind::Object => Ok(DatasetOwner::Object(parent(
            value,
            dto::PlacementKind::Object,
        )?)),
        dto::PlacementKind::Collection => Ok(DatasetOwner::Collection(parent(
            value,
            dto::PlacementKind::Collection,
        )?)),
        _ => Err(MutationError::Invalid),
    }
}
pub(super) fn create(
    kind: RecordKind,
    input: dto::CreateEntityRequest,
    definition: Option<&EntityType>,
    datastore: Option<&str>,
) -> Result<Command, MutationError> {
    if matches!(kind, RecordKind::Spaces | RecordKind::Projects) {
        if !input.type_code.is_missing()
            || !input.properties.is_missing()
            || !input.metadata.is_missing()
        {
            return Err(MutationError::Unsupported);
        }
        let code = option(input.code).ok_or(MutationError::Invalid)?;
        let description = option(input.description).and_then(nullable);
        let command = if kind == RecordKind::Spaces {
            if !input.placement.is_missing() {
                return Err(MutationError::Invalid);
            }
            OrganizationCommand::CreateSpace { code, description }
        } else {
            OrganizationCommand::CreateProject {
                code,
                description,
                space: parent(
                    option(input.placement).ok_or(MutationError::Invalid)?,
                    dto::PlacementKind::Space,
                )?,
            }
        };
        return Ok(Command::Organization(command));
    }
    if !input.description.is_missing() {
        return Err(MutationError::Unsupported);
    }
    let type_code = option(input.type_code).ok_or(MutationError::Invalid)?;
    let definition = definition.ok_or(MutationError::NotFound)?;
    if definition.code != type_code || definition.kind != metadata_kind(kind)? {
        return Err(MutationError::Changed);
    }
    let placement = option(input.placement).ok_or(MutationError::Invalid)?;
    let kind = match kind {
        RecordKind::Collections => CreationKind::Collection {
            project: parent(placement, dto::PlacementKind::Project)?,
        },
        RecordKind::Objects => CreationKind::Object {
            placement: object_placement(placement)?,
            container: None,
        },
        RecordKind::Datasets => CreationKind::ContainerDataset {
            owner: owner(placement)?,
            datastore: datastore
                .filter(|s| !s.is_empty())
                .ok_or(MutationError::Unsupported)?
                .into(),
        },
        _ => return Err(MutationError::Invalid),
    };
    let properties: Properties = properties(option(input.properties), definition)?
        .into_iter()
        .filter_map(|(k, v)| v.map(|v| (k, v)))
        .collect();
    Ok(Command::Create(ResearchCreation {
        kind,
        code: option(input.code),
        type_code,
        properties,
        metadata: metadata(option(input.metadata))?.unwrap_or_default(),
    }))
}
pub(super) fn update(
    kind: RecordKind,
    id: String,
    expected_revision: String,
    input: dto::UpdateEntityRequest,
    current: &CanonicalRecord,
    definition: Option<&EntityType>,
) -> Result<Command, MutationError> {
    if !input.code.is_missing() {
        return Err(MutationError::Protected);
    }
    if matches!(kind, RecordKind::Spaces | RecordKind::Projects) {
        if !input.properties.is_missing() || !input.metadata.is_missing() {
            return Err(MutationError::Unsupported);
        }
        return Ok(Command::Organization(if kind == RecordKind::Spaces {
            if !input.placement.is_missing() {
                return Err(MutationError::Unsupported);
            }
            OrganizationCommand::UpdateSpace {
                id,
                description: nullable(option(input.description).ok_or(MutationError::Invalid)?),
                expected_revision,
            }
        } else {
            OrganizationCommand::UpdateProject {
                id,
                description: option(input.description).map(nullable),
                space: option(input.placement)
                    .map(|v| parent(v, dto::PlacementKind::Space))
                    .transpose()?,
                expected_revision,
            }
        }));
    }
    if !input.description.is_missing() {
        return Err(MutationError::Unsupported);
    }
    let definition = definition.ok_or(MutationError::NotFound)?;
    if Some(definition.code.as_str()) != current_type(current)
        || definition.kind != metadata_kind(kind)?
    {
        return Err(MutationError::Changed);
    }
    let movement = option(input.placement)
        .map(|p| {
            Ok(match kind {
                RecordKind::Collections => Movement::Collection {
                    project: parent(p, dto::PlacementKind::Project)?,
                },
                RecordKind::Objects => Movement::Object {
                    placement: object_placement(p)?,
                },
                RecordKind::Datasets => Movement::Dataset { owner: owner(p)? },
                _ => return Err(MutationError::Invalid),
            })
        })
        .transpose()?;
    Ok(Command::Update(ResearchUpdate {
        kind: metadata_kind(kind)?,
        id,
        expected_revision,
        properties: properties(option(input.properties), definition)?,
        metadata: metadata(option(input.metadata))?,
        movement,
    }))
}
