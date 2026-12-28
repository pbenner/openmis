use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssessmentError {
    Invalid,
    Capacity,
    Unavailable,
}
impl std::fmt::Display for AssessmentError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Compatibility assessment: {self:?}")
    }
}
impl std::error::Error for AssessmentError {}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArtifactIdentity {
    pub bundle_sha256: String,
    pub installer_sha256: String,
    pub server_sha256: String,
    pub source_inventory_sha256: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeIdentity {
    pub build: String,
    pub java_version: String,
    pub postgresql_version: String,
    pub images: BTreeMap<String, String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VerifiedSource {
    pub commit: String,
    pub bundle_sha256: String,
    pub evidence_sha256: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CatalogFingerprint {
    pub rows: u64,
    pub sha256: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DatabaseProfile {
    pub revision: String,
    pub catalog: BTreeMap<String, CatalogFingerprint>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AcceptanceReceipt {
    pub passed: bool,
    pub artifact_sha256: String,
    pub adapter_revision: String,
    pub bundle_sha256: String,
    pub schema_revision: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub format: String,
    pub id: String,
    pub release: String,
    pub adapter_revision: String,
    pub schema_revision: String,
    pub artifacts: ArtifactIdentity,
    pub runtime: RuntimeIdentity,
    pub source: Option<VerifiedSource>,
    pub databases: BTreeMap<String, DatabaseProfile>,
    pub required_services: BTreeMap<String, String>,
    pub supported_behaviors: BTreeSet<String>,
    pub required_acceptance: BTreeSet<String>,
    pub acceptance: BTreeMap<String, AcceptanceReceipt>,
    pub certified_capabilities: BTreeSet<String>,
    /// Omission retains the complete product gate for existing profiles.
    #[serde(default)]
    pub qualification_scope: QualificationScope,
}
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QualificationScope {
    #[default]
    Full,
    CoreRecords,
}
impl QualificationScope {
    fn acceptance_complete(
        self,
        cases: &BTreeSet<String>,
        capabilities: &BTreeSet<String>,
    ) -> bool {
        match self {
            Self::Full => (1..=16).all(|n| cases.contains(&format!("C{n:02}"))),
            Self::CoreRecords => {
                // Scoped evidence never doubles as completion of the broader C03
                // metadata-model changes, C05 writes, recovery or later client work.
                [1, 2, 3, 4, 14, 15, 16]
                    .iter()
                    .all(|n| cases.contains(&format!("US1-C{n:02}")))
                    && capabilities.len() == 1
                    && capabilities.contains("native.records")
            }
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DatabaseObservation {
    pub configured_database: String,
    pub observed_database: String,
    pub configured_cluster: String,
    pub observed_cluster: String,
    pub postgresql_version: String,
    pub revision: String,
    pub catalog: BTreeMap<String, CatalogFingerprint>,
    pub residual_materials: BTreeSet<String>,
    pub required_behaviors: BTreeSet<String>,
    pub registered_stores: BTreeMap<String, String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StorageObservation {
    pub code: String,
    pub configured_uuid: String,
    pub observed_uuid: String,
    pub configured_shares: BTreeSet<String>,
    pub observed_shares: BTreeSet<String>,
    pub root_identity_verified: bool,
    pub layout_verified: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServiceObservation {
    pub artifact_sha256: String,
    pub configuration_sha256: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstallationObservation {
    pub adapter_revision: String,
    pub artifacts: ArtifactIdentity,
    pub runtime: RuntimeIdentity,
    pub source: Option<VerifiedSource>,
    pub databases: BTreeMap<String, DatabaseObservation>,
    pub stores: Vec<StorageObservation>,
    pub services: BTreeMap<String, ServiceObservation>,
    pub required_behaviors: BTreeSet<String>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AssessmentState {
    Compatible,
    Incompatible,
    Incomplete,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum IssueKind {
    Mismatch,
    MissingEvidence,
}
#[derive(Debug, Clone, Serialize)]
pub struct AssessmentIssue {
    pub kind: IssueKind,
    pub category: String,
    pub resource: String,
    pub description: String,
    pub remediation: String,
}
#[derive(Debug, Clone, Serialize)]
pub struct Assessment {
    pub state: AssessmentState,
    pub release: String,
    pub release_bundle_sha256: Option<String>,
    pub source_commit: Option<String>,
    pub issues: Vec<AssessmentIssue>,
    pub certified_capabilities: BTreeSet<String>,
    pub qualification_scope: QualificationScope,
}
pub(super) fn digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}
fn name(value: &str) -> bool {
    !value.is_empty() && value.len() <= 512 && !value.chars().any(char::is_control)
}
fn identifiers<'a>(values: impl IntoIterator<Item = &'a String>) -> bool {
    values.into_iter().all(|s| name(s))
}
fn hashes<'a>(values: impl IntoIterator<Item = &'a String>) -> bool {
    values.into_iter().all(|s| digest(s))
}
fn artifact(a: &ArtifactIdentity) -> bool {
    hashes([
        &a.bundle_sha256,
        &a.installer_sha256,
        &a.server_sha256,
        &a.source_inventory_sha256,
    ])
}
fn runtime(r: &RuntimeIdentity) -> bool {
    name(&r.build)
        && name(&r.java_version)
        && name(&r.postgresql_version)
        && !r.images.is_empty()
        && r.images.len() <= 16
        && identifiers(r.images.keys())
        && hashes(r.images.values())
}
fn source(s: &Option<VerifiedSource>) -> bool {
    s.as_ref().is_none_or(|s| {
        (s.commit.len() == 40 || s.commit.len() == 64)
            && s.commit
                .bytes()
                .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
            && digest(&s.bundle_sha256)
            && digest(&s.evidence_sha256)
    })
}
fn catalog(c: &BTreeMap<String, CatalogFingerprint>) -> bool {
    c.len() <= 32
        && identifiers(c.keys())
        && c.values().all(|v| v.rows <= 100_000 && digest(&v.sha256))
}
fn parse<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T, AssessmentError> {
    if bytes.len() > 4_194_304 {
        return Err(AssessmentError::Capacity);
    }
    serde_json::from_slice(bytes).map_err(|_| AssessmentError::Invalid)
}
impl Profile {
    pub fn from_json(bytes: &[u8]) -> Result<Self, AssessmentError> {
        let v: Self = parse(bytes)?;
        v.validate()?;
        Ok(v)
    }
    pub(super) fn validate(&self) -> Result<(), AssessmentError> {
        let schemas =
            serde_json::to_value(&self.databases).map_err(|_| AssessmentError::Invalid)?;
        let schema_revision = format!(
            "{:x}",
            Sha256::digest(serde_json::to_vec(&schemas).map_err(|_| AssessmentError::Invalid)?)
        );
        if self.format != "openmis.compatibility-profile/1"
            || self.release != "7.0.0"
            || !name(&self.id)
            || !digest(&self.adapter_revision)
            || !digest(&self.schema_revision)
            || self.schema_revision != schema_revision
            || !artifact(&self.artifacts)
            || !runtime(&self.runtime)
            || !source(&self.source)
            || self
                .source
                .as_ref()
                .is_some_and(|s| s.bundle_sha256 != self.artifacts.bundle_sha256)
            || self
                .databases
                .keys()
                .map(String::as_str)
                .collect::<Vec<_>>()
                != ["main", "messages", "pathinfo"]
            || self.databases.values().any(|d| {
                !name(&d.revision)
                    || !catalog(&d.catalog)
                    || !super::catalog::CATEGORIES
                        .iter()
                        .all(|k| d.catalog.contains_key(*k))
            })
            || self.required_services.len() != 3
            || !["as", "dss", "afs"]
                .iter()
                .all(|k| self.required_services.contains_key(*k))
            || !hashes(self.required_services.values())
            || self.supported_behaviors.is_empty()
            || self.supported_behaviors.len() > 4096
            || !identifiers(&self.supported_behaviors)
            || self.required_acceptance.len() > 256
            || !self
                .qualification_scope
                .acceptance_complete(&self.required_acceptance, &self.certified_capabilities)
            || !identifiers(&self.required_acceptance)
            || self.acceptance.len() > 256
            || !identifiers(self.acceptance.keys())
            || self.acceptance.values().any(|a| {
                !hashes([
                    &a.artifact_sha256,
                    &a.adapter_revision,
                    &a.bundle_sha256,
                    &a.schema_revision,
                ])
            })
            || self.certified_capabilities.is_empty()
            || self.certified_capabilities.len() > 256
            || !identifiers(&self.certified_capabilities)
        {
            return Err(AssessmentError::Invalid);
        }
        Ok(())
    }
}
impl InstallationObservation {
    pub fn from_json(bytes: &[u8]) -> Result<Self, AssessmentError> {
        let v: Self = parse(bytes)?;
        v.validate()?;
        Ok(v)
    }
    pub(super) fn validate(&self) -> Result<(), AssessmentError> {
        if !digest(&self.adapter_revision)
            || !artifact(&self.artifacts)
            || !runtime(&self.runtime)
            || !source(&self.source)
            || self.databases.len() > 16
            || !identifiers(self.databases.keys())
            || self.databases.values().any(|d| {
                !identifiers([
                    &d.configured_database,
                    &d.observed_database,
                    &d.configured_cluster,
                    &d.observed_cluster,
                    &d.postgresql_version,
                    &d.revision,
                ]) || !catalog(&d.catalog)
                    || d.residual_materials.len() > 128
                    || !identifiers(&d.residual_materials)
                    || d.required_behaviors.len() > 4096
                    || !identifiers(&d.required_behaviors)
                    || d.registered_stores.len() > 256
                    || !identifiers(d.registered_stores.keys())
                    || !identifiers(d.registered_stores.values())
            })
            || self.services.len() > 64
            || !identifiers(self.services.keys())
            || self
                .services
                .values()
                .any(|s| !hashes([&s.artifact_sha256, &s.configuration_sha256]))
            || self.stores.len() > 256
            || self.stores.iter().any(|s| {
                !identifiers([&s.code, &s.configured_uuid, &s.observed_uuid])
                    || s.configured_shares.is_empty()
                    || s.configured_shares.len() > 256
                    || s.observed_shares.len() > 256
                    || !identifiers(&s.configured_shares)
                    || !identifiers(&s.observed_shares)
            })
            || self.required_behaviors.len() > 4096
            || !identifiers(&self.required_behaviors)
        {
            return Err(AssessmentError::Invalid);
        }
        Ok(())
    }
}
