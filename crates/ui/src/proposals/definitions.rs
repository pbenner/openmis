use super::{REVIEW_FILENAME, edited};
use openmis_contracts::{bundle::*, values::Nullable};
use std::collections::BTreeMap;

type Result<T> = std::result::Result<T, &'static str>;
fn code(code: &str) -> Result<()> {
    if code.is_empty()
        || code.len() > 128
        || !code
            .bytes()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == b'_')
    {
        return Err("Use a code of up to 128 uppercase letters, digits or underscores.");
    }
    Ok(())
}
fn source(id: &str) -> Result<SourceLocation> {
    if id.is_empty()
        || id.len() > 128
        || !id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
    {
        return Err("The new definition needs a unique identifier.");
    }
    Ok(SourceLocation {
        path: RelativePath(REVIEW_FILENAME.into()),
        symbol: format!("proposal.{id}"),
        line: Nullable::Null,
    })
}
fn map(
    bundle: &mut ModelBundle,
    source: SourceLocation,
    kind: InventoryMappingSourceKind,
    pointers: Vec<String>,
) {
    if !bundle.inventory.source_files.contains(&source.path) {
        bundle.inventory.source_files.push(source.path.clone());
    }
    bundle.inventory.mappings.push(InventoryMapping {
        source,
        source_kind: kind,
        normalized_pointers: pointers,
    });
    edited(bundle);
}
fn unique_source(bundle: &ModelBundle, source: &SourceLocation) -> Result<()> {
    if bundle
        .inventory
        .mappings
        .iter()
        .any(|m| m.source.path == source.path && m.source.symbol == source.symbol)
    {
        return Err("This definition identifier is already in use.");
    }
    Ok(())
}
fn text(value: String) -> LocalizedText {
    LocalizedText {
        default: value,
        translations: BTreeMap::new(),
    }
}
fn constraint() -> NativeConstraint {
    NativeConstraint {
        native_value: Nullable::Null,
        required_capability: Nullable::Null,
    }
}

/// Adds a fresh globally unique property and expands it through all descendants.
/// Existing source fields, assignments, constraints and behaviors stay exact.
pub struct PropertyInput {
    pub code: String,
    pub label: String,
    pub description: String,
    pub data_type: PropertyDefinitionDataType,
    pub vocabulary: Option<DefinitionRef>,
    pub reference_target: Option<EntityTypeRef>,
    pub required: bool,
}
pub fn add_property(
    bundle: &mut ModelBundle,
    owner: &EntityTypeRef,
    input: PropertyInput,
    id: &str,
) -> Result<()> {
    code(&input.code)?;
    if input.label.trim().is_empty() {
        return Err("Enter a property label.");
    }
    let source = source(id)?;
    unique_source(bundle, &source)?;
    let d = &bundle.definitions;
    if !d.entity_types.iter().any(|t| &t.r#ref == owner) {
        return Err("Choose an existing type.");
    }
    if d.property_definitions
        .iter()
        .any(|p| p.r#ref.namespace == owner.namespace && p.r#ref.code.0 == input.code)
    {
        return Err("This property code already exists in the namespace.");
    }
    if (input.data_type == PropertyDefinitionDataType::CONTROLLEDVOCABULARY)
        != input.vocabulary.is_some()
        || input
            .vocabulary
            .as_ref()
            .is_some_and(|r| !d.vocabularies.iter().any(|v| &v.r#ref == r))
    {
        return Err("Choose an existing vocabulary for a vocabulary property.");
    }
    let reference = matches!(
        input.data_type,
        PropertyDefinitionDataType::OBJECT | PropertyDefinitionDataType::SAMPLE
    );
    if reference != input.reference_target.is_some()
        || input.reference_target.as_ref().is_some_and(|r| {
            r.kind != EntityTypeRefKind::Object || !d.entity_types.iter().any(|t| &t.r#ref == r)
        })
    {
        return Err("Choose an existing object type for a relationship property.");
    }
    let property = DefinitionRef {
        namespace: owner.namespace.clone(),
        code: Code(input.code),
    };
    let property_index = bundle.definitions.property_definitions.len();
    bundle
        .definitions
        .property_definitions
        .push(PropertyDefinition {
            r#ref: property.clone(),
            label: LocalizedLabel {
                default: input.label,
                translations: BTreeMap::new(),
            },
            description: text(input.description),
            data_type: input.data_type.clone(),
            multiplicity: Multiplicity {
                mode: MultiplicityMode::Single,
                min_items: Nullable::Null,
                max_items: Nullable::Null,
                unique_items: false,
                item_nullable: false,
            },
            units: Nullable::Null,
            vocabulary: input.vocabulary.map_or(Nullable::Null, Nullable::Value),
            reference_target: input
                .reference_target
                .map_or(Nullable::Null, Nullable::Value),
            dynamic_behavior: Nullable::Null,
            previous_versions: vec![],
            ontology_iris: vec![],
            widget: PropertyDefinitionWidget::Default,
            native_metadata: vec![],
            source: source.clone(),
            raw_metadata: vec![],
        });
    let declaration = Identifier(format!("proposal/{id}"));
    let mut pointers = vec![format!("/definitions/propertyDefinitions/{property_index}")];
    for (index, t) in bundle.definitions.entity_types.iter_mut().enumerate() {
        let declared = &t.r#ref == owner;
        if !declared && !t.ancestry.linearization.contains(owner) {
            continue;
        }
        let assignment = if declared {
            declaration.clone()
        } else {
            Identifier(format!("proposal/{id}/inherited/{index}"))
        };
        if declared {
            t.ancestry.declared_assignments.push(assignment.clone());
        }
        t.ancestry.effective_assignments.push(assignment.clone());
        pointers.push(format!(
            "/definitions/propertyAssignments/{}",
            bundle.definitions.property_assignments.len()
        ));
        bundle
            .definitions
            .property_assignments
            .push(PropertyAssignment {
                id: assignment,
                owner_type: t.r#ref.clone(),
                property: property.clone(),
                origin: if declared {
                    PropertyAssignmentOrigin::Declared
                } else {
                    PropertyAssignmentOrigin::Inherited
                },
                declared_in: owner.clone(),
                source_assignment: if declared {
                    Nullable::Null
                } else {
                    Nullable::Value(declaration.clone())
                },
                overrides: vec![],
                required: input.required,
                visible_in_edit: true,
                section: text(String::new()),
                ordinal: Nullable::Null,
                uniqueness: constraint(),
                internal_assignment: constraint(),
                source: source.clone(),
                raw_metadata: vec![],
            });
    }
    let capability = if reference {
        Some("openmis.model/object-reference/1")
    } else if input.data_type == PropertyDefinitionDataType::JSON {
        Some("openmis.model/json/1")
    } else {
        None
    };
    if let Some(capability) = capability
        && !bundle
            .required_capabilities
            .iter()
            .any(|c| c.0 == capability)
    {
        bundle
            .required_capabilities
            .push(Capability(capability.into()));
    }
    map(
        bundle,
        source,
        InventoryMappingSourceKind::PropertyAssignment,
        pointers,
    );
    Ok(())
}
pub fn add_type(
    bundle: &mut ModelBundle,
    reference: EntityTypeRef,
    description: String,
    id: &str,
) -> Result<()> {
    code(&reference.code.0)?;
    if reference.namespace.0.is_empty() || reference.namespace.0.len() > 128 {
        return Err("Enter a namespace.");
    }
    let source = source(id)?;
    unique_source(bundle, &source)?;
    if bundle
        .definitions
        .entity_types
        .iter()
        .any(|t| t.r#ref == reference)
    {
        return Err("This type already exists.");
    }
    let index = bundle.definitions.entity_types.len();
    bundle.definitions.entity_types.push(EntityType {
        generated_code: if reference.kind == EntityTypeRefKind::Object {
            Nullable::Value(EntityTypeGeneratedCodeValue {
                auto_generate: false,
                prefix: Nullable::Null,
                behavior: Nullable::Null,
            })
        } else {
            Nullable::Null
        },
        r#ref: reference,
        description: text(description),
        previous_versions: vec![],
        ontology_iris: vec![],
        ancestry: Ancestry {
            declared_parents: vec![],
            linearization: vec![],
            declared_assignments: vec![],
            effective_assignments: vec![],
        },
        validation_behavior: Nullable::Null,
        dataset_presentation: Nullable::Null,
        source: source.clone(),
        raw_metadata: vec![],
    });
    map(
        bundle,
        source,
        InventoryMappingSourceKind::EntityType,
        vec![format!("/definitions/entityTypes/{index}")],
    );
    Ok(())
}
pub fn add_vocabulary(
    bundle: &mut ModelBundle,
    reference: DefinitionRef,
    description: String,
    id: &str,
) -> Result<()> {
    code(&reference.code.0)?;
    if reference.namespace.0.is_empty() || reference.namespace.0.len() > 128 {
        return Err("Enter a namespace.");
    }
    let source = source(id)?;
    unique_source(bundle, &source)?;
    if bundle
        .definitions
        .vocabularies
        .iter()
        .any(|v| v.r#ref == reference)
    {
        return Err("This vocabulary already exists.");
    }
    let index = bundle.definitions.vocabularies.len();
    bundle.definitions.vocabularies.push(Vocabulary {
        r#ref: reference,
        description: text(description),
        url_template: Nullable::Null,
        previous_versions: vec![],
        ontology_iris: vec![],
        source: source.clone(),
        raw_metadata: vec![],
    });
    map(
        bundle,
        source,
        InventoryMappingSourceKind::Vocabulary,
        vec![format!("/definitions/vocabularies/{index}")],
    );
    Ok(())
}
pub fn add_term(
    bundle: &mut ModelBundle,
    vocabulary: &DefinitionRef,
    term_code: String,
    label: String,
    id: &str,
) -> Result<()> {
    code(&term_code)?;
    let source = source(id)?;
    unique_source(bundle, &source)?;
    if !bundle
        .definitions
        .vocabularies
        .iter()
        .any(|v| &v.r#ref == vocabulary)
    {
        return Err("Choose an existing vocabulary.");
    }
    if bundle
        .definitions
        .vocabulary_terms
        .iter()
        .any(|t| &t.vocabulary == vocabulary && t.code.0 == term_code)
    {
        return Err("This term already exists in the vocabulary.");
    }
    let index = bundle.definitions.vocabulary_terms.len();
    bundle.definitions.vocabulary_terms.push(VocabularyTerm {
        vocabulary: vocabulary.clone(),
        code: Code(term_code),
        label: text(label),
        description: text(String::new()),
        official: true,
        ordinal: Nullable::Null,
        previous_versions: vec![],
        ontology_iris: vec![],
        source: source.clone(),
        raw_metadata: vec![],
    });
    map(
        bundle,
        source,
        InventoryMappingSourceKind::VocabularyTerm,
        vec![format!("/definitions/vocabularyTerms/{index}")],
    );
    Ok(())
}
/// Changing a declared requirement propagates to its inherited expansions.
/// Inherited fields must be edited at their declaration, never silently detached.
pub fn set_required(bundle: &mut ModelBundle, index: usize, required: bool) -> Result<()> {
    let assignment = bundle
        .definitions
        .property_assignments
        .get(index)
        .ok_or("Choose an assignment.")?;
    if assignment.origin == PropertyAssignmentOrigin::Inherited {
        return Err("Edit the requirement on its declaring type.");
    }
    if assignment.required == required {
        return Ok(());
    }
    let id = assignment.id.clone();
    for a in &mut bundle.definitions.property_assignments {
        if a.id == id || a.source_assignment == Nullable::Value(id.clone()) {
            a.required = required;
        }
    }
    edited(bundle);
    Ok(())
}
