//! Presentation of an explicit published node. Server enforcement remains mandatory.
use super::model::{FormModel, Guidance};
use openmis_contracts::{bundle as b, dto, values::Nullable};

pub(super) fn apply(model: &mut FormModel, g: Guidance<'_>) -> Result<(), &'static str> {
    let p = g.process;
    let c = g.context;
    let node =
        openmis_contracts::process_context::select(p, c, model.kind.clone(), &model.type_code)
            .map_err(|error| error.code())?;
    let catalog = g
        .metadata
        .get(&c.binding.schema_release_id.0)
        .ok_or("The pinned metadata model is unavailable.")?;
    // This exact published revision retains its approved release after provider
    // withdrawal. Native incompatibility still blocks the form and submission.
    if !matches!(
        catalog.release.entry.availability,
        dto::SchemaCatalogEntryAvailability::Active
            | dto::SchemaCatalogEntryAvailability::Available
            | dto::SchemaCatalogEntryAvailability::Withdrawn
    ) {
        return Err("The selected metadata model is unavailable for new submissions.");
    }
    let rows = g.metadata.properties(&c.binding)?;
    for row in rows {
        let field = model
            .fields
            .iter_mut()
            .find(|f| f.code == row.reference.property_code)
            .ok_or("The native type is missing a source property assignment.")?;
        let source = g.metadata.property_definition(&c.binding, &field.code)?;
        let kind = match source.data_type {
            b::PropertyDefinitionDataType::BOOLEAN => "boolean",
            b::PropertyDefinitionDataType::CONTROLLEDVOCABULARY => "vocabulary",
            b::PropertyDefinitionDataType::DATE => "date",
            b::PropertyDefinitionDataType::HYPERLINK => "hyperlink",
            b::PropertyDefinitionDataType::INTEGER => "integer",
            b::PropertyDefinitionDataType::REAL => "real",
            b::PropertyDefinitionDataType::TIMESTAMP => "timestamp",
            b::PropertyDefinitionDataType::XML => "xml",
            b::PropertyDefinitionDataType::JSON => "json",
            b::PropertyDefinitionDataType::OBJECT | b::PropertyDefinitionDataType::SAMPLE => {
                "object"
            }
            b::PropertyDefinitionDataType::VARCHAR => "text",
            b::PropertyDefinitionDataType::MULTILINEVARCHAR => "multiline_text",
        };
        let vocabulary = match &source.vocabulary {
            Nullable::Value(v) => Some(v.code.0.as_str()),
            _ => None,
        };
        let reference = match &source.reference_target {
            Nullable::Value(v) => Some(v.code.0.as_str()),
            _ => None,
        };
        if kind != field.scalar_kind
            || (source.multiplicity.mode == b::MultiplicityMode::Multiple) != field.array
            || vocabulary != field.vocabulary.as_deref()
            || reference != field.reference_type.as_deref()
        {
            return Err("The native property no longer matches the pinned metadata model.");
        }
        field.source_required |= row.source_required;
        field.required |= row.source_required;
        // A hidden source assignment cannot become an editable process control.
        if row.hidden {
            field.visible = false;
            field.editable = false;
        }
    }
    for required in node
        .required_properties
        .iter()
        .filter(|r| r.r#type == c.binding)
    {
        let field = model
            .fields
            .iter_mut()
            .find(|f| f.code == required.property_code)
            .ok_or("The node requires information that is not available on the native type.")?;
        field.process_required = true;
        field.required = true;
    }
    match p.workspace.kind {
        dto::EntityKind::Spaces => model
            .placements
            .retain(|p| *p != dto::PlacementKind::Shared),
        dto::EntityKind::Projects => model
            .placements
            .retain(|p| !matches!(p, dto::PlacementKind::Shared | dto::PlacementKind::Space)),
        _ => return Err("The process workspace is not a space or project."),
    }
    model.process_context = Some(c.clone());
    Ok(())
}
