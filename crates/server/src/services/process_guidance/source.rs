use super::*;
use openmis_compatibility::openbis_7_0::model_projection;
use openmis_domain::{
    catalog::CatalogRelease,
    metadata::{
        bundle::{ModelBundle, Nullable},
        preview::{DefinitionKey, DefinitionKind},
    },
    process::{CatalogResolver, CatalogSelection, ProcessDraft, ResolvedType, TypeKind},
};
use std::collections::BTreeSet;

pub(super) struct Catalog(BTreeMap<String, (CatalogRelease, ModelBundle)>);
impl CatalogResolver for Catalog {
    fn approved_release(&self, id: &str) -> Option<CatalogSelection<'_>> {
        self.0
            .get(id)
            .map(|(release, bundle)| CatalogSelection { release, bundle })
    }
}
pub(super) async fn load(
    control: &ControlStore,
    draft: &ProcessDraft,
) -> Result<Catalog, CoordinatorError> {
    let mut entries = BTreeMap::new();
    let mut bytes = 0_usize;
    if draft.schema_release_ids.len() > 64 {
        return Err(CoordinatorError::Busy);
    }
    for id in &draft.schema_release_ids {
        let release = control
            .catalog_release(id)
            .await
            .map_err(|_| CoordinatorError::Unavailable)?
            .ok_or_else(incompatible)?;
        let document = control
            .catalog_document(id)
            .await
            .map_err(|_| CoordinatorError::Unavailable)?
            .ok_or_else(incompatible)?;
        bytes = bytes
            .checked_add(document.len())
            .ok_or(CoordinatorError::Busy)?;
        if bytes > 512 * 1024 * 1024 {
            return Err(CoordinatorError::Busy);
        }
        let bundle = crate::model_bundle::parse(&document).map_err(|_| incompatible())?;
        entries.insert(id.clone(), (release, bundle));
    }
    Ok(Catalog(entries))
}
pub(super) fn project(
    catalog: &Catalog,
    repositories: &BTreeMap<String, SourceSemantics>,
    binding: &ResolvedType<'_>,
) -> Result<Vec<TargetDefinition>, CoordinatorError> {
    let (kind, name) = match binding.binding.kind {
        TypeKind::Objects => (DefinitionKind::Object, "object"),
        TypeKind::Collections => (DefinitionKind::Collection, "collection"),
        TypeKind::Datasets => (DefinitionKind::Dataset, "dataset"),
    };
    let owner = format!("{name}:{}", binding.binding.type_code);
    let mut keys = BTreeSet::from([DefinitionKey {
        kind,
        code: binding.binding.type_code.clone(),
        owner: None,
    }]);
    let mut vocabularies = BTreeSet::new();
    if let Nullable::Value(behavior) = &binding.definition.validation_behavior {
        keys.insert(DefinitionKey {
            kind: DefinitionKind::Behavior,
            code: behavior.code.0.clone(),
            owner: None,
        });
    }
    for property in &binding.properties {
        let code = property.definition.r#ref.code.0.clone();
        keys.insert(DefinitionKey {
            kind: DefinitionKind::Property,
            code: code.clone(),
            owner: None,
        });
        keys.insert(DefinitionKey {
            kind: DefinitionKind::Assignment,
            code,
            owner: Some(owner.clone()),
        });
        if let Nullable::Value(v) = &property.definition.vocabulary {
            vocabularies.insert(v.code.0.clone());
        }
    }
    let mut selected = BTreeMap::new();
    for (release, bundle) in catalog.0.values() {
        let mut policy = None;
        for repository in release.source_repositories() {
            let semantics = *repositories.get(&repository).ok_or_else(incompatible)?;
            if policy.is_some_and(|p| p != semantics) {
                return Err(incompatible());
            }
            policy = Some(semantics);
        }
        let projection = model_projection::project(bundle, policy.ok_or_else(incompatible)?)
            .map_err(|_| incompatible())?;
        for target in projection {
            let include = keys.contains(&target.key)
                || target.key.kind == DefinitionKind::Vocabulary
                    && vocabularies.contains(&target.key.code)
                || target.key.kind == DefinitionKind::Term
                    && target
                        .key
                        .owner
                        .as_ref()
                        .is_some_and(|o| vocabularies.contains(o));
            if include
                && let Some(previous) = selected.insert(target.key.clone(), target.clone())
                && previous != target
            {
                return Err(incompatible());
            }
        }
    }
    if keys.iter().any(|key| !selected.contains_key(key)) {
        return Err(incompatible());
    }
    Ok(selected.into_values().collect())
}
