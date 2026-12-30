//! One bounded index per composition; bindings do not repeatedly scan a bundle.
use super::{CatalogSelection, ProcessError, TypeKind, TypeRef};
use crate::metadata::bundle::{EntityType, EntityTypeRef, PropertyAssignment, PropertyDefinition};
use std::collections::BTreeMap;

type TypeKey = (String, TypeKind, String);
type OwnerKey = (String, TypeKind, String, String);
#[derive(Default)]
pub(super) struct Index<'a> {
    types: BTreeMap<TypeKey, Vec<&'a EntityType>>,
    assignments: BTreeMap<OwnerKey, Vec<&'a PropertyAssignment>>,
    properties: BTreeMap<(String, String), Vec<&'a PropertyDefinition>>,
}
impl<'a> Index<'a> {
    pub fn new(selected: impl Iterator<Item = CatalogSelection<'a>>) -> Self {
        let mut index = Self::default();
        for entry in selected {
            for t in &entry.bundle.definitions.entity_types {
                index
                    .types
                    .entry((
                        entry.release.id().to_owned(),
                        TypeKind::from(&t.r#ref.kind),
                        t.r#ref.code.0.clone(),
                    ))
                    .or_default()
                    .push(t);
            }
            for a in &entry.bundle.definitions.property_assignments {
                index
                    .assignments
                    .entry((
                        entry.release.id().to_owned(),
                        TypeKind::from(&a.owner_type.kind),
                        a.owner_type.namespace.0.clone(),
                        a.owner_type.code.0.clone(),
                    ))
                    .or_default()
                    .push(a);
            }
            for p in &entry.bundle.definitions.property_definitions {
                index
                    .properties
                    .entry((p.r#ref.namespace.0.clone(), p.r#ref.code.0.clone()))
                    .or_default()
                    .push(p);
            }
        }
        index
    }
    pub fn entity(&self, binding: &TypeRef) -> Result<&'a EntityType, ProcessError> {
        let values = self
            .types
            .get(&(
                binding.schema_release_id.clone(),
                binding.kind,
                binding.type_code.clone(),
            ))
            .ok_or(ProcessError::MissingType)?;
        if values.len() != 1 {
            return Err(ProcessError::AmbiguousDefinition);
        }
        Ok(values[0])
    }
    pub fn assignments(&self, release: &str, owner: &EntityTypeRef) -> &[&'a PropertyAssignment] {
        self.assignments
            .get(&(
                release.to_owned(),
                TypeKind::from(&owner.kind),
                owner.namespace.0.clone(),
                owner.code.0.clone(),
            ))
            .map_or(&[], Vec::as_slice)
    }
    pub fn property(
        &self,
        assignment: &PropertyAssignment,
    ) -> Result<&'a PropertyDefinition, ProcessError> {
        let values = self
            .properties
            .get(&(
                assignment.property.namespace.0.clone(),
                assignment.property.code.0.clone(),
            ))
            .ok_or(ProcessError::MissingProperty)?;
        let property = values.first().ok_or(ProcessError::MissingProperty)?;
        if values.iter().any(|other| other != property) {
            return Err(ProcessError::AmbiguousDefinition);
        }
        Ok(property)
    }
}
