//! Research relations are distinct from workflow dependencies and containment.
use crate::{
    entities::values::{Multiplicity, PropertyValue, ScalarValue},
    metadata::definitions::EntityKind,
};
use std::collections::BTreeSet;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    pub kind: EntityKind,
    pub id: String,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelationKind {
    SemanticReference,
    ParentChild,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelationInput {
    pub kind: RelationKind,
    /// Parent for provenance; property owner for semantic references.
    pub source: Endpoint,
    /// Child for provenance; referenced object for semantic references.
    pub target: Endpoint,
    pub property_code: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Relation {
    pub id: String,
    pub revision: String,
    pub edge: RelationInput,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelationViolation {
    Invalid,
    Cardinality,
    AlreadyExists,
    NotFound,
    Cycle,
}
impl RelationInput {
    /// Definition/type, permissions, lifecycle and graph reachability remain
    /// mandatory checks against the locked native state.
    pub fn validate_shape(&self) -> Result<(), RelationViolation> {
        if [&self.source.id, &self.target.id]
            .iter()
            .any(|id| id.is_empty() || id.len() > 512 || id.contains('\0'))
        {
            return Err(RelationViolation::Invalid);
        }
        match self.kind {
            RelationKind::SemanticReference => {
                if self.target.kind != EntityKind::Object
                    || self.property_code.as_ref().is_none_or(|code| {
                        code.is_empty() || code.len() > 256 || code.contains('\0')
                    })
                {
                    return Err(RelationViolation::Invalid);
                }
            }
            RelationKind::ParentChild => {
                if self.property_code.is_some()
                    || self.source.kind != self.target.kind
                    || self.source.kind == EntityKind::Collection
                {
                    return Err(RelationViolation::Invalid);
                }
                if self.source.id == self.target.id {
                    return Err(RelationViolation::Cycle);
                }
            }
        }
        Ok(())
    }
}

/// Edit membership of one reference property, retaining all unrelated values.
/// The complete proposed property map must still pass required/type/model rules.
pub fn semantic_edit(
    current: Option<&PropertyValue>,
    multiplicity: Multiplicity,
    target: &str,
    add: bool,
) -> Result<Option<PropertyValue>, RelationViolation> {
    if target.is_empty()
        || target.len() > 512
        || target.contains('\0')
        || multiplicity == Multiplicity::OrderedArray
    {
        return Err(RelationViolation::Invalid);
    }
    let mut value = current.cloned().unwrap_or_else(|| PropertyValue {
        native_datatype: "SAMPLE".into(),
        multiplicity,
        values: Vec::new(),
    });
    if value.native_datatype != "SAMPLE"
        || value.multiplicity != multiplicity
        || value.values.len() > 4096
        || value
            .values
            .iter()
            .any(|v| !matches!(v, ScalarValue::Object(_)))
        || value.values.iter().collect::<BTreeSet<_>>().len() != value.values.len()
        || (multiplicity == Multiplicity::Single && value.values.len() > 1)
    {
        return Err(RelationViolation::Invalid);
    }
    let member = ScalarValue::Object(target.into());
    let present = value.values.iter().position(|v| v == &member);
    if add {
        if present.is_some() {
            return Err(RelationViolation::AlreadyExists);
        }
        if multiplicity == Multiplicity::Single && !value.values.is_empty() {
            return Err(RelationViolation::Cardinality);
        }
        if value.values.len() == 4096 {
            return Err(RelationViolation::Invalid);
        }
        value.values.push(member);
    } else {
        value
            .values
            .remove(present.ok_or(RelationViolation::NotFound)?);
    }
    Ok((!value.values.is_empty()).then_some(value))
}
