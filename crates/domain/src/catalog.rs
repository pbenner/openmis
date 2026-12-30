//! Immutable supplied-source identity, independent of activation and process use.
use crate::metadata::bundle::{InventoryMethod, ModelBundle, Nullable};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
mod reviewed;
pub use reviewed::ReviewedOrigin;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuthorityPolicy {
    pub id: String,
    pub repository: String,
    pub revision: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SuppliedArtifact {
    pub provider: String,
    pub package_id: String,
    pub generation: String,
    pub version: String,
    pub source_repository: String,
    pub source_revision: String,
    pub content_digest: String,
    pub authority_ids: Vec<String>,
    pub bundle_path: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CatalogManifest {
    pub format: String,
    pub revision: String,
    pub fixture_only: bool,
    pub authorities: Vec<AuthorityPolicy>,
    pub releases: Vec<SuppliedArtifact>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CatalogError {
    Invalid,
    Identity,
    Authority,
    Conflict,
    Unavailable,
    Budget,
}

/// Source approval does not attest behavior on a particular native installation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum CatalogCompatibility {
    NotAssessed,
    Compatible { profile_revision: String },
    Blocked { reasons: Vec<String> },
}

pub fn digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn identifier(value: &str) -> bool {
    !value.is_empty() && value.len() <= 512 && !value.chars().any(|c| c.is_control())
}
impl CatalogManifest {
    pub fn validate(&self) -> Result<(), CatalogError> {
        if self.format != "openmis.catalog/1"
            || !identifier(&self.revision)
            || self.releases.len() > 256
            || self.authorities.len() > 256
        {
            return Err(CatalogError::Invalid);
        }
        let mut authorities = BTreeMap::new();
        for policy in &self.authorities {
            if !identifier(&policy.id)
                || !identifier(&policy.revision)
                || !identifier(&policy.repository)
                || authorities.insert(&policy.id, policy).is_some()
            {
                return Err(CatalogError::Authority);
            }
        }
        let mut identities = BTreeSet::new();
        for release in &self.releases {
            if [
                &release.provider,
                &release.package_id,
                &release.generation,
                &release.version,
                &release.source_repository,
                &release.source_revision,
            ]
            .iter()
            .any(|s| !identifier(s))
                || !digest(&release.content_digest)
                || release.authority_ids.is_empty()
                || release.authority_ids.len() > 32
            {
                return Err(CatalogError::Invalid);
            }
            let mut required = BTreeSet::new();
            for id in &release.authority_ids {
                let authority = authorities.get(id).ok_or(CatalogError::Authority)?;
                if !required.insert(id) || authority.repository != release.source_repository {
                    return Err(CatalogError::Authority);
                }
            }
            if !identities.insert(&release.content_digest) {
                return Err(CatalogError::Conflict);
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CatalogRelease {
    id: String,
    provider: String,
    package_id: String,
    generation: String,
    version: String,
    source_repository: String,
    source_revision: String,
    content_digest: String,
    authority_ids: Vec<String>,
    policy_revision: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reviewed_origin: Option<ReviewedOrigin>,
}
impl CatalogRelease {
    /// Only trusted product configuration calls this constructor. Candidate
    /// bundle fields, local admin requests and review flags never supply it.
    pub fn supplied(
        manifest: &CatalogManifest,
        artifact: &SuppliedArtifact,
        bundle: &ModelBundle,
        actual_digest: &str,
    ) -> Result<Self, CatalogError> {
        manifest.validate()?;
        if bundle.inventory.method == InventoryMethod::ProposedDeclarativeSource {
            return Err(CatalogError::Authority);
        }
        if !manifest.releases.contains(artifact) {
            return Err(CatalogError::Identity);
        }
        let source_revision = match (
            &bundle.provenance.source_commit,
            &bundle.provenance.source_archive_digest,
        ) {
            (Nullable::Value(commit), _) => format!("git:{}", commit.0),
            (_, Nullable::Value(archive)) => format!("sha256:{}", archive.value),
            _ => return Err(CatalogError::Identity),
        };
        if actual_digest != artifact.content_digest
            || bundle.package.id.0 != artifact.package_id
            || bundle.package.generation != artifact.generation
            || bundle.package.version != artifact.version
            || bundle.provenance.source_uri != artifact.source_repository
            || source_revision != artifact.source_revision
        {
            return Err(CatalogError::Identity);
        }
        Ok(Self {
            id: format!("schema:{}", actual_digest),
            provider: artifact.provider.clone(),
            package_id: artifact.package_id.clone(),
            generation: artifact.generation.clone(),
            version: artifact.version.clone(),
            source_repository: artifact.source_repository.clone(),
            source_revision,
            content_digest: actual_digest.into(),
            authority_ids: artifact.authority_ids.clone(),
            policy_revision: manifest.revision.clone(),
            reviewed_origin: None,
        })
    }
    pub fn id(&self) -> &str {
        &self.id
    }
    pub fn package_id(&self) -> &str {
        &self.package_id
    }
    pub fn provider(&self) -> &str {
        &self.provider
    }
    pub fn source_revision(&self) -> &str {
        &self.source_revision
    }
    pub fn generation(&self) -> &str {
        &self.generation
    }
    pub fn version(&self) -> &str {
        &self.version
    }
    pub fn source_repository(&self) -> &str {
        &self.source_repository
    }
    pub fn content_digest(&self) -> &str {
        &self.content_digest
    }
    pub fn authority_ids(&self) -> &[String] {
        &self.authority_ids
    }
    pub fn policy_revision(&self) -> &str {
        &self.policy_revision
    }
    pub fn reviewed_origin(&self) -> Option<&ReviewedOrigin> {
        self.reviewed_origin.as_ref()
    }
    /// Every source authority retains its own repository across compositions.
    pub fn authority_repositories(&self) -> BTreeMap<String, String> {
        self.reviewed_origin.as_ref().map_or_else(
            || {
                self.authority_ids
                    .iter()
                    .map(|id| (id.clone(), self.source_repository.clone()))
                    .collect()
            },
            |r| r.authority_repositories.clone(),
        )
    }
    pub fn source_repositories(&self) -> BTreeSet<String> {
        self.authority_repositories().into_values().collect()
    }
    /// An installed supplied baseline is inspectable; activation is separate.
    pub fn native_active(&self) -> bool {
        false
    }
}
