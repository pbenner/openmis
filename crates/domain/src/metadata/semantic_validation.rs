//! Pure metadata validation. Successful validation never constitutes source review,
//! authorization, existing-record compatibility or permission to activate a model.
use super::bundle::*;
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[path = "bundle_ancestry.rs"]
mod ancestry;
#[path = "bundle_inventory.rs"]
mod inventory;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum DefinitionKind {
    Object,
    Collection,
    Dataset,
    Property,
    Assignment,
    Vocabulary,
    Term,
    Behavior,
}

pub struct ResolvedDependency<'a> {
    /// Already obtained from a trusted catalog, never from bundle metadata alone.
    pub bundle: &'a ModelBundle,
    pub digest: &'a str,
}

/// Application-owned evidence and target-profile boundary. No method is resolved
/// from a caller's approval annotations or ambient environment. Unknowns fail.
pub trait BundleEnvironment {
    /// Map identity domains to actual native namespaces, detecting alias collisions.
    fn native_namespace(&self, namespace: &str) -> Option<String>;
    fn supports_capability(&self, capability: &str) -> bool;
    /// Resolve a source unit syntax through an explicit registered capability.
    fn unit_capability(&self, _syntax: &str) -> Option<&str> {
        None
    }
    /// Bind identity, kind, source digest and capability to independent native evidence.
    fn verifies_behavior(&self, behavior: &BehaviorReference) -> bool;
    /// Check against independently inventoried source, including symbols/omissions.
    fn verifies_inventory(&self, bundle: &ModelBundle) -> bool;
    fn dependency(&self, dependency: &Dependency) -> Option<ResolvedDependency<'_>>;
    /// Existing, authorized native definitions may supply deployment vocabularies.
    /// This does not allow resolving undeclared external package dependencies.
    fn native_reference(&self, kind: DefinitionKind, reference: &DefinitionRef) -> bool;
    /// Version-pinned native code, datatype, unit and constraint support. Unknown
    /// profile semantics must return false, even for structurally valid fields.
    fn supports_definition(&self, kind: DefinitionKind, definition: &Value) -> bool;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SemanticError {
    Budget,
    Namespace,
    DuplicateIdentity,
    Dependency,
    Inventory,
    RequiredSemantics,
    UnsupportedCapability,
    UnverifiedBehavior,
    UnsupportedDefinition,
    MissingReference,
    Ancestry,
    Assignment,
}
type Result<T> = std::result::Result<T, SemanticError>;
type Key = (DefinitionKind, String, String);

pub(crate) fn nullable<T>(value: &Nullable<T>) -> Option<&T> {
    match value {
        Nullable::Value(value) => Some(value),
        Nullable::Null => None,
    }
}
fn kind(value: &EntityTypeRefKind) -> DefinitionKind {
    match value {
        EntityTypeRefKind::Object => DefinitionKind::Object,
        EntityTypeRefKind::Collection => DefinitionKind::Collection,
        EntityTypeRefKind::Dataset => DefinitionKind::Dataset,
    }
}
fn key(
    environment: &dyn BundleEnvironment,
    kind: DefinitionKind,
    reference: &DefinitionRef,
) -> Result<Key> {
    Ok((
        kind,
        environment
            .native_namespace(&reference.namespace.0)
            .ok_or(SemanticError::Namespace)?,
        reference.code.0.clone(),
    ))
}
fn entity_ref(reference: &EntityTypeRef) -> DefinitionRef {
    DefinitionRef {
        namespace: reference.namespace.clone(),
        code: reference.code.clone(),
    }
}
fn entity_key(environment: &dyn BundleEnvironment, reference: &EntityTypeRef) -> Result<Key> {
    key(environment, kind(&reference.kind), &entity_ref(reference))
}

fn semantic_value(value: &impl Serialize) -> Result<Value> {
    let mut value =
        serde_json::to_value(value).map_err(|_| SemanticError::UnsupportedDefinition)?;
    fn strip(value: &mut Value) {
        match value {
            Value::Object(object) => {
                object.remove("source");
                object.remove("rawMetadata");
                for child in object.values_mut() {
                    strip(child);
                }
            }
            Value::Array(values) => {
                for child in values {
                    strip(child);
                }
            }
            _ => {}
        }
    }
    strip(&mut value);
    Ok(value)
}

struct Index<'a> {
    entities: BTreeMap<Key, &'a EntityType>,
    properties: BTreeMap<Key, &'a PropertyDefinition>,
    vocabularies: BTreeMap<Key, &'a Vocabulary>,
    behaviors: BTreeMap<Key, &'a BehaviorReference>,
    terms: BTreeMap<Key, &'a VocabularyTerm>,
    assignments: BTreeMap<String, &'a PropertyAssignment>,
}
fn insert<'a, T: Serialize>(
    map: &mut BTreeMap<Key, &'a T>,
    key: Key,
    value: &'a T,
    local: &mut BTreeSet<Key>,
) -> Result<()> {
    if !local.insert(key.clone()) {
        return Err(SemanticError::DuplicateIdentity);
    }
    if let Some(old) = map.get(&key) {
        if semantic_value(old)? != semantic_value(value)? {
            return Err(SemanticError::DuplicateIdentity);
        }
    } else {
        map.insert(key, value);
    }
    Ok(())
}
impl<'a> Index<'a> {
    fn build(bundles: &[&'a ModelBundle], environment: &dyn BundleEnvironment) -> Result<Self> {
        let mut index = Self {
            entities: BTreeMap::new(),
            properties: BTreeMap::new(),
            vocabularies: BTreeMap::new(),
            behaviors: BTreeMap::new(),
            terms: BTreeMap::new(),
            assignments: BTreeMap::new(),
        };
        for bundle in bundles {
            let mut local = BTreeSet::new();
            let d = &bundle.definitions;
            for value in &d.entity_types {
                insert(
                    &mut index.entities,
                    entity_key(environment, &value.r#ref)?,
                    value,
                    &mut local,
                )?;
            }
            for value in &d.property_definitions {
                insert(
                    &mut index.properties,
                    key(environment, DefinitionKind::Property, &value.r#ref)?,
                    value,
                    &mut local,
                )?;
            }
            for value in &d.vocabularies {
                insert(
                    &mut index.vocabularies,
                    key(environment, DefinitionKind::Vocabulary, &value.r#ref)?,
                    value,
                    &mut local,
                )?;
            }
            for value in &d.behavior_references {
                insert(
                    &mut index.behaviors,
                    key(environment, DefinitionKind::Behavior, &value.r#ref)?,
                    value,
                    &mut local,
                )?;
            }
            for value in &d.vocabulary_terms {
                let mut identity = key(environment, DefinitionKind::Term, &value.vocabulary)?;
                identity.2.push('\0');
                identity.2.push_str(&value.code.0);
                insert(&mut index.terms, identity, value, &mut local)?;
            }
            let mut ids = BTreeSet::new();
            for value in &d.property_assignments {
                if !ids.insert(&value.id.0) {
                    return Err(SemanticError::DuplicateIdentity);
                }
                if let Some(old) = index.assignments.get(&value.id.0) {
                    if semantic_value(old)? != semantic_value(value)? {
                        return Err(SemanticError::DuplicateIdentity);
                    }
                } else {
                    index.assignments.insert(value.id.0.clone(), value);
                }
            }
        }
        if index.entities.len()
            + index.properties.len()
            + index.vocabularies.len()
            + index.behaviors.len()
            + index.assignments.len()
            + index.terms.len()
            > 65536
        {
            return Err(SemanticError::Budget);
        }
        Ok(index)
    }
    fn reference(
        &self,
        environment: &dyn BundleEnvironment,
        kind: DefinitionKind,
        r: &DefinitionRef,
    ) -> Result<()> {
        let k = key(environment, kind, r)?;
        let found = match kind {
            DefinitionKind::Object | DefinitionKind::Collection | DefinitionKind::Dataset => {
                self.entities.contains_key(&k)
            }
            DefinitionKind::Property => self.properties.contains_key(&k),
            DefinitionKind::Vocabulary => self.vocabularies.contains_key(&k),
            DefinitionKind::Behavior => self.behaviors.contains_key(&k),
            _ => false,
        };
        if found || (kind != DefinitionKind::Behavior && environment.native_reference(kind, r)) {
            Ok(())
        } else {
            Err(SemanticError::MissingReference)
        }
    }
    fn behavior(
        &self,
        environment: &dyn BundleEnvironment,
        r: &Nullable<DefinitionRef>,
        expected: BehaviorReferenceKind,
    ) -> Result<()> {
        if let Some(reference) = nullable(r) {
            let behavior = self
                .behaviors
                .get(&key(environment, DefinitionKind::Behavior, reference)?)
                .ok_or(SemanticError::MissingReference)?;
            if behavior.kind != expected || !environment.verifies_behavior(behavior) {
                return Err(SemanticError::UnverifiedBehavior);
            }
        }
        Ok(())
    }
}

fn collect<'a>(
    bundle: &'a ModelBundle,
    environment: &'a dyn BundleEnvironment,
    active: &mut BTreeSet<String>,
    seen: &mut BTreeMap<String, (&'a ModelBundle, Option<String>)>,
    result: &mut Vec<&'a ModelBundle>,
) -> Result<()> {
    if active.len() >= 32 || seen.len() >= 64 {
        return Err(SemanticError::Budget);
    }
    if !active.insert(bundle.package.id.0.clone()) {
        return Err(SemanticError::Dependency);
    }
    let mut dependencies = BTreeSet::new();
    for dependency in &bundle.dependencies {
        if !dependencies.insert(&dependency.package_id.0)
            || active.contains(&dependency.package_id.0)
        {
            return Err(SemanticError::Dependency);
        }
        let resolved = environment
            .dependency(dependency)
            .ok_or(SemanticError::Dependency)?;
        let target = resolved.bundle;
        let digest = nullable(&dependency.bundle_digest).map(|d| d.value.as_str());
        if target.package.id != dependency.package_id
            || target.package.version != dependency.version
            || target.package.generation != dependency.generation
            || (nullable(&dependency.source_commit).is_some()
                && target.provenance.source_commit != dependency.source_commit)
            || digest.is_some_and(|digest| digest != resolved.digest)
            || (digest.is_none() && nullable(&dependency.source_commit).is_none())
        {
            return Err(SemanticError::Dependency);
        }
        if let Some((old, old_digest)) = seen.get(&target.package.id.0) {
            if *old != target || old_digest.as_deref() != Some(resolved.digest) {
                return Err(SemanticError::Dependency);
            }
        } else {
            seen.insert(
                target.package.id.0.clone(),
                (target, Some(resolved.digest.into())),
            );
            collect(target, environment, active, seen, result)?;
        }
    }
    active.remove(&bundle.package.id.0);
    result.push(bundle);
    Ok(())
}

fn metadata(values: &[RawMetadata]) -> Result<()> {
    if values.iter().any(|m| m.required) {
        Err(SemanticError::RequiredSemantics)
    } else {
        Ok(())
    }
}
fn support(
    environment: &dyn BundleEnvironment,
    kind: DefinitionKind,
    value: &impl Serialize,
) -> Result<()> {
    if environment.supports_definition(
        kind,
        &serde_json::to_value(value).map_err(|_| SemanticError::UnsupportedDefinition)?,
    ) {
        Ok(())
    } else {
        Err(SemanticError::UnsupportedDefinition)
    }
}
fn capability(bundle: &ModelBundle, environment: &dyn BundleEnvironment, name: &str) -> Result<()> {
    if bundle.required_capabilities.iter().any(|c| c.0 == name)
        && environment.supports_capability(name)
    {
        Ok(())
    } else {
        Err(SemanticError::UnsupportedCapability)
    }
}

/// Caller must first parse using the shared schema boundary. The environment is
/// application-owned; this function deliberately returns no approval credential.
pub fn validate_bundle(bundle: &ModelBundle, environment: &dyn BundleEnvironment) -> Result<()> {
    let mut bundles = Vec::new();
    collect(
        bundle,
        environment,
        &mut BTreeSet::new(),
        &mut BTreeMap::new(),
        &mut bundles,
    )?;
    let index = Index::build(&bundles, environment)?;
    ancestry::validate(&index, environment)?;
    for bundle in &bundles {
        inventory::validate(bundle)?;
        if !environment.verifies_inventory(bundle) {
            return Err(SemanticError::Inventory);
        }
        metadata(&bundle.raw_metadata)?;
        capability(bundle, environment, "openmis.model/base/1")?;
        for required in &bundle.required_capabilities {
            capability(bundle, environment, &required.0)?;
        }
        let d = &bundle.definitions;
        for value in &d.behavior_references {
            metadata(&value.raw_metadata)?;
            capability(bundle, environment, &value.required_capability.0)?;
            if !environment.verifies_behavior(value) {
                return Err(SemanticError::UnverifiedBehavior);
            }
        }
        for value in &d.entity_types {
            metadata(&value.raw_metadata)?;
            support(environment, kind(&value.r#ref.kind), value)?;
            index.behavior(
                environment,
                &value.validation_behavior,
                BehaviorReferenceKind::EntityValidation,
            )?;
            if let Some(generated) = nullable(&value.generated_code) {
                index.behavior(
                    environment,
                    &generated.behavior,
                    BehaviorReferenceKind::CodeGeneration,
                )?;
            }
        }
        for value in &d.property_definitions {
            metadata(&value.raw_metadata)?;
            metadata(&value.native_metadata)?;
            support(environment, DefinitionKind::Property, value)?;
            if let Some(vocabulary) = nullable(&value.vocabulary) {
                index.reference(environment, DefinitionKind::Vocabulary, vocabulary)?;
            }
            if let Some(target) = nullable(&value.reference_target) {
                index.reference(environment, kind(&target.kind), &entity_ref(target))?;
            }
            index.behavior(
                environment,
                &value.dynamic_behavior,
                BehaviorReferenceKind::PropertyDynamic,
            )?;
            if let Some(units) = nullable(&value.units) {
                let required = environment
                    .unit_capability(&units.source_syntax)
                    .ok_or(SemanticError::UnsupportedCapability)?;
                capability(bundle, environment, required)?;
            }
            if value.multiplicity.mode == MultiplicityMode::Multiple {
                capability(bundle, environment, "openmis.model/multiple-values/1")?;
            }
            if value.data_type == PropertyDefinitionDataType::JSON {
                capability(bundle, environment, "openmis.model/json/1")?;
            }
            if matches!(
                value.data_type,
                PropertyDefinitionDataType::OBJECT | PropertyDefinitionDataType::SAMPLE
            ) {
                capability(bundle, environment, "openmis.model/object-reference/1")?;
            }
            if let (Some(min), Some(max)) = (
                nullable(&value.multiplicity.min_items),
                nullable(&value.multiplicity.max_items),
            ) && min
                .as_u64()
                .zip(max.as_u64())
                .is_none_or(|(min, max)| min > max)
            {
                return Err(SemanticError::UnsupportedDefinition);
            }
        }
        for value in &d.property_assignments {
            metadata(&value.raw_metadata)?;
            support(environment, DefinitionKind::Assignment, value)?;
            index.reference(environment, DefinitionKind::Property, &value.property)?;
            if !index
                .entities
                .contains_key(&entity_key(environment, &value.owner_type)?)
            {
                return Err(SemanticError::MissingReference);
            }
            for constraint in [&value.uniqueness, &value.internal_assignment] {
                if nullable(&constraint.native_value).is_some() {
                    capability(
                        bundle,
                        environment,
                        &nullable(&constraint.required_capability)
                            .ok_or(SemanticError::RequiredSemantics)?
                            .0,
                    )?;
                }
            }
        }
        for value in &d.vocabularies {
            metadata(&value.raw_metadata)?;
            support(environment, DefinitionKind::Vocabulary, value)?;
        }
        let mut terms = BTreeSet::new();
        for value in &d.vocabulary_terms {
            metadata(&value.raw_metadata)?;
            support(environment, DefinitionKind::Term, value)?;
            index.reference(environment, DefinitionKind::Vocabulary, &value.vocabulary)?;
            if !terms.insert((
                key(environment, DefinitionKind::Vocabulary, &value.vocabulary)?,
                &value.code.0,
            )) {
                return Err(SemanticError::DuplicateIdentity);
            }
        }
    }
    Ok(())
}
