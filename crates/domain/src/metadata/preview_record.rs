//! Durable preview inputs and observations; none of these are activation authority.
use super::preview::{Assessment, DefinitionKey, TargetDefinition};
use crate::proposal::ReviewEvidence;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ApprovedSource {
    CatalogRelease {
        schema_release_id: String,
    },
    ApprovedProposal {
        proposal_id: String,
        candidate_revision: String,
    },
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManagedScope {
    pub revision: Option<String>,
    pub definitions: Vec<DefinitionKey>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreviewInput {
    pub actor: String,
    pub source: ApprovedSource,
    pub bundle_revision: String,
    pub proposal_resource_revision: Option<String>,
    pub review_evidence: Vec<ReviewEvidence>,
    pub package_id: String,
    pub generation: String,
    pub scope: ManagedScope,
    pub desired: Vec<TargetDefinition>,
    pub assessment: Assessment,
    pub created_at_unix_micros: i64,
    pub expires_at_unix_micros: i64,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelPreview {
    pub id: String,
    pub revision: String,
    pub input: PreviewInput,
}
