use crate::catalog::{CatalogIndex, Release, entity_ref};
use openmis_contracts::{bundle as b, dto};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Write,
    sync::Arc,
};

/// A portable per-editor artifact budget. Only explicitly pinned releases are
/// retained; no implicit upgrade or unbounded catalog prefetch occurs.
const MAX_CACHED_BYTES: usize = 128 * 1024 * 1024;
#[derive(Default, Clone)]
pub struct Metadata {
    releases: BTreeMap<String, (Arc<CatalogIndex>, usize)>,
}
#[derive(Clone, PartialEq)]
pub struct TypeChoice {
    pub binding: dto::ProcessTypeRef,
    pub label: String,
}
#[derive(Clone, PartialEq)]
pub struct PropertyRow {
    pub reference: dto::ProcessPropertyRef,
    pub label: String,
    pub data_type: String,
    pub source_required: bool,
    pub hidden: bool,
}
struct Count(usize);
impl Write for Count {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0 = self.0.saturating_add(bytes.len());
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
pub fn kind(kind: &b::EntityTypeRefKind) -> dto::ProcessTypeRefKind {
    match kind {
        b::EntityTypeRefKind::Object => dto::ProcessTypeRefKind::Objects,
        b::EntityTypeRefKind::Collection => dto::ProcessTypeRefKind::Collections,
        b::EntityTypeRefKind::Dataset => dto::ProcessTypeRefKind::Datasets,
    }
}
impl Metadata {
    pub fn insert(&mut self, release: Release) -> Result<(), &'static str> {
        let id = release.entry.id.0.clone();
        if let Some((existing, _)) = self.releases.get(&id) {
            let mut identity = release.entry.clone();
            identity.availability = existing.release.entry.availability.clone();
            if identity != existing.release.entry || release.bundle != existing.release.bundle {
                return Err("The immutable release changed. Reload the editor before continuing.");
            }
            if release.entry.availability == existing.release.entry.availability {
                return Ok(());
            }
        }
        if self.releases.len() >= 64 && !self.releases.contains_key(&id) {
            return Err("At most 64 metadata-model releases can be pinned.");
        }
        let mut size = Count(0);
        serde_json::to_writer(&mut size, release.as_ref())
            .map_err(|_| "The metadata model could not be read.")?;
        if size.0
            + self
                .releases
                .iter()
                .filter(|(key, _)| *key != &id)
                .map(|(_, (_, size))| size)
                .sum::<usize>()
            > MAX_CACHED_BYTES
        {
            return Err(
                "The selected metadata models are too large to keep in this editor. Use fewer releases.",
            );
        }
        self.releases
            .insert(id, (Arc::new(CatalogIndex::new(release)), size.0));
        Ok(())
    }
    pub fn get(&self, id: &str) -> Option<&Arc<CatalogIndex>> {
        self.releases.get(id).map(|(r, _)| r)
    }
    pub fn remove(&mut self, id: &str) {
        self.releases.remove(id);
    }
    pub fn can_pin(&self, release: &dto::SchemaCatalogRelease) -> Result<(), &'static str> {
        if !matches!(
            release.entry.availability,
            dto::SchemaCatalogEntryAvailability::Active
                | dto::SchemaCatalogEntryAvailability::Available
        ) {
            return Err("This release is not available for new process bindings.");
        }
        if self.releases.values().any(|(r, _)| {
            r.release.entry.package_id == release.entry.package_id
                && r.release.entry.generation == release.entry.generation
                && r.release.entry.id != release.entry.id
        }) {
            return Err(
                "A release from this package generation is already pinned. Remove its bindings and unpin it before selecting a replacement.",
            );
        }
        Ok(())
    }
    pub fn choices(&self, ids: &[dto::Id], query: &str) -> Vec<TypeChoice> {
        let query = query.to_lowercase();
        let mut choices = vec![];
        for id in ids {
            if let Some(catalog) = self.get(&id.0) {
                let release = &catalog.release;
                let types = &release.bundle.0.definitions.entity_types;
                let mut counts = BTreeMap::new();
                for t in types {
                    *counts
                        .entry((crate::catalog::kind(&t.r#ref.kind), t.r#ref.code.0.as_str()))
                        .or_insert(0) += 1;
                }
                for t in types {
                    // The public process reference has no namespace selector. Never
                    // guess when this code/kind is ambiguous within the release.
                    if counts[&(crate::catalog::kind(&t.r#ref.kind), t.r#ref.code.0.as_str())] != 1
                    {
                        continue;
                    }
                    let label = format!(
                        "{} · {} · {}",
                        release.entry.package_id,
                        release.entry.version,
                        entity_ref(&t.r#ref)
                    );
                    if label.to_lowercase().contains(&query) {
                        choices.push(TypeChoice {
                            binding: dto::ProcessTypeRef {
                                schema_release_id: id.clone(),
                                kind: kind(&t.r#ref.kind),
                                type_code: t.r#ref.code.0.clone(),
                            },
                            label,
                        });
                    }
                }
            }
        }
        choices
    }
    pub fn property_definition(
        &self,
        binding: &dto::ProcessTypeRef,
        code: &str,
    ) -> Result<&b::PropertyDefinition, &'static str> {
        let catalog = self
            .get(&binding.schema_release_id.0)
            .ok_or("The pinned metadata model is unavailable.")?;
        let definitions = &catalog.release.bundle.0.definitions;
        let entity = definitions
            .entity_types
            .iter()
            .find(|t| t.r#ref.code.0 == binding.type_code && kind(&t.r#ref.kind) == binding.kind)
            .ok_or("The source type is unavailable.")?;
        let assignment = definitions
            .property_assignments
            .iter()
            .find(|a| a.owner_type == entity.r#ref && a.property.code.0 == code)
            .ok_or("The source assignment is unavailable.")?;
        let mut candidates = self
            .releases
            .values()
            .flat_map(|(c, _)| &c.release.bundle.0.definitions.property_definitions)
            .filter(|p| p.r#ref == assignment.property);
        let property = candidates
            .next()
            .ok_or("The source property is unavailable.")?;
        if candidates.any(|p| p != property) {
            return Err("The source property is ambiguous.");
        }
        Ok(property)
    }
    pub fn properties(
        &self,
        binding: &dto::ProcessTypeRef,
    ) -> Result<Vec<PropertyRow>, &'static str> {
        let release = &self
            .get(&binding.schema_release_id.0)
            .ok_or("The pinned metadata model is unavailable.")?
            .release;
        let d = &release.bundle.0.definitions;
        let mut found = d
            .entity_types
            .iter()
            .filter(|t| t.r#ref.code.0 == binding.type_code && kind(&t.r#ref.kind) == binding.kind);
        let t = found
            .next()
            .ok_or("The bound type is missing from this release.")?;
        if found.next().is_some() {
            return Err("The bound type is ambiguous in this release.");
        }
        let mut properties: BTreeMap<(&str, &str), Vec<&b::PropertyDefinition>> = BTreeMap::new();
        for p in self
            .releases
            .values()
            .flat_map(|(c, _)| &c.release.bundle.0.definitions.property_definitions)
        {
            properties
                .entry((&p.r#ref.namespace.0, &p.r#ref.code.0))
                .or_default()
                .push(p);
        }
        let effective: BTreeSet<_> = t
            .ancestry
            .effective_assignments
            .iter()
            .map(|id| id.0.as_str())
            .collect();
        let mut rows = vec![];
        for a in d
            .property_assignments
            .iter()
            .filter(|a| a.owner_type == t.r#ref && effective.contains(a.id.0.as_str()))
        {
            let candidates = properties
                .get(&(a.property.namespace.0.as_str(), a.property.code.0.as_str()))
                .ok_or("A bound property definition is unavailable.")?;
            let p = candidates[0];
            if candidates.iter().any(|other| *other != p) {
                return Err("A property definition differs between the pinned releases.");
            }
            rows.push(PropertyRow {
                reference: dto::ProcessPropertyRef {
                    r#type: binding.clone(),
                    property_code: p.r#ref.code.0.clone(),
                },
                label: p.label.r#default.clone(),
                data_type: format!("{:?}", p.data_type),
                source_required: a.required,
                hidden: !a.visible_in_edit,
            });
        }
        let codes: BTreeSet<_> = rows
            .iter()
            .map(|row| row.reference.property_code.as_str())
            .collect();
        if rows.len() != effective.len() || codes.len() != rows.len() {
            return Err("The effective property assignments are incomplete or ambiguous.");
        }
        Ok(rows)
    }
}
