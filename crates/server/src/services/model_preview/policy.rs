use super::*;
use openmis_compatibility::openbis_7_0::model_projection::{SourceSemantics, project};
use openmis_domain::metadata::semantic_validation::{BundleEnvironment, validate_bundle};
use std::collections::BTreeMap;

pub trait ModelPolicy: Send + Sync {
    fn prepare(&self, source: &ResolvedSource) -> Result<Vec<TargetDefinition>, Error>;
}
/// Operator-owned evidence/capabilities and explicit repository semantics.
/// Inventory evidence and dependency resolution come from the registered
/// environment, never from unverified annotations in a proposed bundle.
pub struct RegisteredModelPolicy<E> {
    environment: E,
    repositories: BTreeMap<String, SourceSemantics>,
}
impl<E: BundleEnvironment + Send + Sync> RegisteredModelPolicy<E> {
    pub fn new(
        environment: E,
        repositories: BTreeMap<String, SourceSemantics>,
    ) -> Result<Self, Error> {
        if repositories.is_empty()
            || repositories.len() > 256
            || repositories.keys().any(|r| r.is_empty() || r.len() > 2048)
        {
            return Err(Error::Invalid);
        }
        Ok(Self {
            environment,
            repositories,
        })
    }
}
impl<E: BundleEnvironment + Send + Sync> ModelPolicy for RegisteredModelPolicy<E> {
    fn prepare(&self, source: &ResolvedSource) -> Result<Vec<TargetDefinition>, Error> {
        let mut selected = None;
        for repository in source.repositories() {
            let semantics = *self
                .repositories
                .get(repository)
                .ok_or(Error::SourceRejected)?;
            if selected.is_some_and(|s| s != semantics) {
                return Err(Error::SourceRejected);
            }
            selected = Some(semantics);
        }
        validate_bundle(source.bundle(), &self.environment).map_err(|_| Error::Invalid)?;
        project(source.bundle(), selected.ok_or(Error::SourceRejected)?).map_err(|_| Error::Invalid)
    }
}
