//! Equivalent of one measured native rule; never evaluates supplied source code.
use super::behaviors::normalize_value;
use openmis_domain::{
    entities::values::{Multiplicity, Properties, ScalarValue},
    metadata::{
        definitions::{BehaviorReference, EntityKind, EntityType, Requirement},
        validation::{Reason, ValidationError},
    },
};
use sha2::{Digest, Sha256};

pub const DATE_RANGE_NAME: &str = "DEFAULT_EXPERIMENT.date_range_validation";
pub const DATE_RANGE_CAPABILITY: &str = "openmis.bam/date-range-validation/1";
pub const DATE_RANGE_SHA256: &str =
    "f892833195a3a7001b40e41b42ade2563e8fd5d45008089c4aa2f49fbe4163da";

pub fn supports_rule(rule: &BehaviorReference) -> bool {
    rule.id == DATE_RANGE_NAME
        && rule.kind == "ENTITY_VALIDATION"
        && rule.plugin_type == "JYTHON"
        && rule.entity_kind.as_deref() == Some("EXPERIMENT")
        && rule.available
        && rule.source_sha256 == DATE_RANGE_SHA256
        && format!("{:x}", Sha256::digest(rule.source.as_bytes())) == DATE_RANGE_SHA256
}

pub fn supports_requirement(definition: &EntityType, requirement: &Requirement) -> bool {
    matches!(requirement, Requirement::ValidationScript(rule) if supports_rule(rule))
        && definition.kind == EntityKind::Collection
        && ["START_DATE", "END_DATE"].iter().all(|code| {
            definition.assignments.iter().any(|assignment| {
                assignment.definition.code == *code
                    && assignment.definition.datatype == "TIMESTAMP"
                    && !assignment.definition.multivalued
            })
        })
}

fn rendered(value: Option<&str>) -> Result<Option<String>, ValidationError> {
    value
        .map(|value| {
            let normalized = normalize_value("TIMESTAMP", value)?;
            match normalized.values.into_iter().next() {
                Some(ScalarValue::Timestamp(value)) => Ok(value),
                _ => Err(ValidationError::new(Reason::InvalidValue)),
            }
        })
        .transpose()
}

/// Native rendered timestamps are UTC whole-second strings. The shipped Jython
/// rule compares those strings; absence on either side is accepted. Both native
/// isNew modes were measured and have identical outcomes for this exact digest.
pub fn date_range(
    start: Option<&str>,
    end: Option<&str>,
) -> Result<Option<&'static str>, ValidationError> {
    let start = rendered(start)?;
    let end = rendered(end)?;
    Ok(match (start, end) {
        (Some(start), Some(end)) if start > end => Some("End date cannot be before start date!"),
        _ => None,
    })
}

fn timestamp<'a>(values: &'a Properties, code: &str) -> Result<Option<&'a str>, ValidationError> {
    let Some(value) = values.get(code) else {
        return Ok(None);
    };
    if value.native_datatype == "TIMESTAMP"
        && value.multiplicity == Multiplicity::Single
        && let [ScalarValue::Timestamp(value)] = value.values.as_slice()
    {
        return Ok(Some(value));
    }
    Err(ValidationError::new(Reason::TypeMismatch).at(code))
}

/// Called on the complete normalized values, including retained values on update.
pub fn validate(definition: &EntityType, values: &Properties) -> Result<(), ValidationError> {
    for requirement in &definition.requirements {
        if let Requirement::ValidationScript(_) = requirement {
            if !supports_requirement(definition, requirement) {
                return Err(ValidationError::new(Reason::UnverifiedBehavior));
            }
            if date_range(
                timestamp(values, "START_DATE")?,
                timestamp(values, "END_DATE")?,
            )?
            .is_some()
            {
                return Err(ValidationError::new(Reason::InvalidValue).at("END_DATE"));
            }
        }
    }
    Ok(())
}
