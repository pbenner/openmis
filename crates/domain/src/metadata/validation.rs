//! Structural rules for a complete proposed record. Updates must first merge
//! explicit changes with the current record; absence here means unset.
use super::definitions::{EntityType, PropertyDefinition, Requirement};
use crate::entities::values::{Multiplicity, Properties, ScalarValue};
use std::collections::BTreeSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    MissingRequired,
    UnknownProperty,
    WrongMultiplicity,
    TypeMismatch,
    InvalidValue,
    Protected,
    UnverifiedBehavior,
    UnverifiedAncestry,
    ReferenceUnavailable,
    UniqueConflict,
    UnrepresentableEmpty,
    Budget,
    Unavailable,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidationError {
    pub property: Option<String>,
    pub reason: Reason,
}
impl ValidationError {
    pub fn new(reason: Reason) -> Self {
        Self {
            property: None,
            reason,
        }
    }
    pub fn at(mut self, code: &str) -> Self {
        self.property = Some(code.into());
        self
    }
}
impl std::fmt::Display for ValidationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never echo property contents, script source, hidden target IDs or SQL.
        write!(f, "Metadata validation: {:?}", self.reason)
    }
}
impl std::error::Error for ValidationError {}

pub fn multiplicity(definition: &PropertyDefinition) -> Result<Multiplicity, ValidationError> {
    use Multiplicity::*;
    match (definition.datatype.as_str(), definition.multivalued) {
        ("ARRAY_INTEGER" | "ARRAY_REAL" | "ARRAY_STRING" | "ARRAY_TIMESTAMP", false) => {
            Ok(OrderedArray)
        }
        ("SAMPLE" | "CONTROLLEDVOCABULARY", true) => Ok(UnorderedSet),
        (
            "VARCHAR"
            | "MULTILINE_VARCHAR"
            | "INTEGER"
            | "REAL"
            | "BOOLEAN"
            | "DATE"
            | "TIMESTAMP"
            | "HYPERLINK"
            | "XML"
            | "JSON"
            | "SAMPLE"
            | "CONTROLLEDVOCABULARY",
            false,
        ) => Ok(Single),
        _ => Err(ValidationError::new(Reason::UnverifiedBehavior)),
    }
}
fn matches_type(kind: &str, value: &ScalarValue) -> bool {
    use ScalarValue::*;
    matches!(
        (kind, value),
        ("VARCHAR" | "ARRAY_STRING", Text(_))
            | ("MULTILINE_VARCHAR", MultilineText(_))
            | ("INTEGER" | "ARRAY_INTEGER", Integer(_))
            | ("REAL" | "ARRAY_REAL", Real(_))
            | ("BOOLEAN", Boolean(_))
            | ("DATE", Date(_))
            | ("TIMESTAMP" | "ARRAY_TIMESTAMP", Timestamp(_))
            | ("HYPERLINK", Hyperlink(_))
            | ("XML", Xml(_))
            | ("JSON", Json(_))
            | ("SAMPLE", Object(_))
            | ("CONTROLLEDVOCABULARY", Vocabulary { .. })
            | (
                "ARRAY_INTEGER" | "ARRAY_REAL" | "ARRAY_STRING" | "ARRAY_TIMESTAMP",
                Null
            )
    )
}
pub fn validate_shape(
    definition: &EntityType,
    values: &Properties,
    previous: Option<&Properties>,
) -> Result<(), ValidationError> {
    validate_shape_with_capabilities(definition, values, previous, |_| false)
}

/// Pure structural check with an adapter-owned capability resolver. The adapter
/// must bind the full rule identity and run its verified equivalent on normalized
/// values before accepting a write. The default entry point enables no rules.
pub fn validate_shape_with_capabilities(
    definition: &EntityType,
    values: &Properties,
    previous: Option<&Properties>,
    verified: impl Fn(&Requirement) -> bool,
) -> Result<(), ValidationError> {
    use Reason::*;
    let error = ValidationError::new;
    if definition.internal
        || definition
            .requirements
            .iter()
            .any(|r| matches!(r, Requirement::InternalType))
    {
        return Err(error(Protected));
    }
    if !definition.ancestry.is_empty() {
        return Err(error(UnverifiedAncestry));
    }
    if definition
        .object_options
        .as_ref()
        .is_some_and(|o| o.inherit_properties)
        || definition.requirements.iter().any(|r| {
            !matches!(
                r,
                Requirement::GeneratedCode { .. }
                    | Requirement::UniqueProperty { .. }
                    | Requirement::ObjectReference { .. }
            ) && !verified(r)
        })
    {
        return Err(error(UnverifiedBehavior));
    }
    if values.len() > 4096 || definition.assignments.len() > 4096 {
        return Err(error(Budget));
    }
    let mut codes = BTreeSet::new();
    for assignment in &definition.assignments {
        let property = &assignment.definition;
        let code = &property.code;
        if !codes.insert(code) {
            return Err(error(UnverifiedBehavior));
        }
        if assignment.behavior.is_some()
            || assignment.pattern.is_some()
            || assignment.pattern_kind.is_some()
            || assignment.pattern_regex.is_some()
            || property.schema.is_some()
            || property.transformation.is_some()
        {
            return Err(error(UnverifiedBehavior).at(code));
        }
        let expected = multiplicity(property).map_err(|e| e.at(code))?;
        let current = values.get(code);
        if (assignment.internal || property.internal)
            && current != previous.and_then(|p| p.get(code))
        {
            return Err(error(Protected).at(code));
        }
        if assignment.required && current.is_none() {
            return Err(error(MissingRequired).at(code));
        }
        let Some(value) = current else { continue };
        if value.native_datatype != property.datatype {
            return Err(error(TypeMismatch).at(code));
        }
        if value.multiplicity != expected
            || (expected == Multiplicity::Single && value.values.len() != 1)
        {
            return Err(error(WrongMultiplicity).at(code));
        }
        if value.values.len() > 4096 {
            return Err(error(Budget).at(code));
        }
        if value.values.is_empty() {
            return Err(error(UnrepresentableEmpty).at(code));
        }
        if value
            .values
            .iter()
            .any(|v| !matches_type(&property.datatype, v))
        {
            return Err(error(TypeMismatch).at(code));
        }
        if expected == Multiplicity::UnorderedSet
            && value.values.iter().collect::<BTreeSet<_>>().len() != value.values.len()
        {
            return Err(error(InvalidValue).at(code));
        }
    }
    if let Some(code) = values.keys().find(|code| !codes.contains(code)) {
        return Err(error(UnknownProperty).at(code));
    }
    Ok(())
}
