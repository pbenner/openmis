//! Inactive metadata candidates and inherited source-review obligations.
//! Hashing is an injected boundary; candidate metadata never establishes approval.
use crate::{
    catalog::{CatalogRelease, digest},
    metadata::bundle::ModelBundle,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProposalDraft {
    pub title: String,
    pub rationale: String,
    pub base_schema_release_ids: Vec<String>,
    pub candidate_bundle: ModelBundle,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BaseIdentity {
    pub id: String,
    pub content_digest: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CandidateIdentity {
    pub digest: String,
    pub revision: String,
    pub bases: Vec<BaseIdentity>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceLineage {
    pub release_ids: Vec<String>,
    pub authority_ids: Vec<String>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProposalState {
    Draft,
    InReview,
    ChangesRequested,
    Rejected,
    Approved,
    Superseded,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewDecision {
    Approved,
    ChangesRequested,
    Rejected,
    Pending,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerificationState {
    Verified,
    Unverified,
    Unavailable,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewEvidence {
    pub authority_id: String,
    pub source_repository: String,
    pub reviewer_id: String,
    pub decision: ReviewDecision,
    pub candidate_revision: String,
    pub candidate_digest: String,
    pub base_schema_release_ids: Vec<String>,
    pub evidence_uri: String,
    pub verification_state: VerificationState,
    pub verified_at_unix_micros: Option<i64>,
    pub policy_revision: String,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Proposal {
    pub id: String,
    pub revision: String,
    pub draft: ProposalDraft,
    pub candidate: CandidateIdentity,
    pub proposer_id: String,
    pub lineage: SourceLineage,
    pub state: ProposalState,
    pub review_evidence: Vec<ReviewEvidence>,
    pub edited_by: String,
    pub updated_at_unix_micros: i64,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProposalError {
    Invalid,
    Budget,
    MissingBase,
    DuplicateBase,
    Authority,
    Digest,
}
fn identifier(s: &str) -> bool {
    !s.is_empty() && s.len() <= 512 && !s.chars().any(|c| c.is_control())
}
impl ProposalDraft {
    pub fn validate(&self) -> Result<(), ProposalError> {
        if !identifier(&self.title)
            || self.base_schema_release_ids.is_empty()
            || self
                .base_schema_release_ids
                .iter()
                .any(|id| !identifier(id))
        {
            return Err(ProposalError::Invalid);
        }
        if self.rationale.len() > 65_536 || self.base_schema_release_ids.len() > 64 {
            return Err(ProposalError::Budget);
        }
        if self
            .base_schema_release_ids
            .iter()
            .collect::<BTreeSet<_>>()
            .len()
            != self.base_schema_release_ids.len()
        {
            return Err(ProposalError::DuplicateBase);
        }
        Ok(())
    }
}
/// Versioned canonical representation: recursively sorted JSON object keys,
/// preserved array order and exact JSON number/string representations. Title,
/// rationale and review status deliberately do not participate in this identity.
pub fn candidate_identity(
    draft: &ProposalDraft,
    bases: &[CatalogRelease],
    hash: impl Fn(&[u8]) -> String,
) -> Result<CandidateIdentity, ProposalError> {
    draft.validate()?;
    let mut selected = BTreeMap::new();
    for id in &draft.base_schema_release_ids {
        let mut matches = bases.iter().filter(|b| b.id() == id);
        let base = matches.next().ok_or(ProposalError::MissingBase)?;
        if matches.next().is_some() {
            return Err(ProposalError::DuplicateBase);
        }
        selected.insert(id.clone(), base.content_digest().to_owned());
    }
    let body = canonical_bundle(&draft.candidate_bundle)?;
    let content_digest = hash(&body);
    if !digest(&content_digest) {
        return Err(ProposalError::Digest);
    }
    let bases: Vec<_> = selected
        .into_iter()
        .map(|(id, content_digest)| BaseIdentity { id, content_digest })
        .collect();
    let mut material =
        json!({"format":"openmis.candidate/1","candidate_digest":content_digest,"bases":bases});
    material.sort_all_objects();
    let revision_digest = hash(&serde_json::to_vec(&material).map_err(|_| ProposalError::Invalid)?);
    if !digest(&revision_digest) {
        return Err(ProposalError::Digest);
    }
    Ok(CandidateIdentity {
        digest: content_digest,
        revision: format!("candidate:{revision_digest}"),
        bases,
    })
}
pub fn canonical_bundle(bundle: &ModelBundle) -> Result<Vec<u8>, ProposalError> {
    let mut candidate = serde_json::to_value(bundle).map_err(|_| ProposalError::Invalid)?;
    candidate.sort_all_objects();
    let body = serde_json::to_vec(&candidate).map_err(|_| ProposalError::Invalid)?;
    if body.len() > 64 * 1024 * 1024 {
        return Err(ProposalError::Budget);
    }
    Ok(body)
}
/// Bases, authoritative definition ownership and previous audited lineage all
/// contribute obligations. Renaming a package or changing bases removes none.
pub fn derive_lineage(
    bases: &[CatalogRelease],
    affected: &[CatalogRelease],
    previous: Option<&SourceLineage>,
) -> Result<SourceLineage, ProposalError> {
    if bases.is_empty() || bases.len() > 64 || affected.len() > 256 {
        return Err(ProposalError::Budget);
    }
    let mut releases = BTreeSet::new();
    let mut authorities = BTreeSet::new();
    for release in bases.iter().chain(affected) {
        if release.authority_ids().is_empty() {
            return Err(ProposalError::Authority);
        }
        releases.insert(release.id().to_owned());
        authorities.extend(release.authority_ids().iter().cloned());
        if let Some(origin) = release.reviewed_origin() {
            releases.extend(origin.lineage.release_ids.iter().cloned());
            authorities.extend(origin.lineage.authority_ids.iter().cloned());
        }
    }
    if let Some(previous) = previous {
        releases.extend(previous.release_ids.iter().cloned());
        authorities.extend(previous.authority_ids.iter().cloned());
    }
    if releases.len() > 512
        || authorities.len() > 256
        || releases.iter().chain(&authorities).any(|s| !identifier(s))
    {
        return Err(ProposalError::Budget);
    }
    Ok(SourceLineage {
        release_ids: releases.into_iter().collect(),
        authority_ids: authorities.into_iter().collect(),
    })
}
/// Conservative native-code ownership lookup inputs. Logical namespace renaming
/// does not evade ownership of the same native definitions in the pinned profile.
pub fn referenced_codes(bundle: &ModelBundle) -> Result<Vec<String>, ProposalError> {
    fn walk(
        value: &serde_json::Value,
        codes: &mut BTreeSet<String>,
        depth: usize,
    ) -> Result<(), ProposalError> {
        if depth > 128 {
            return Err(ProposalError::Budget);
        }
        match value {
            serde_json::Value::Object(fields) => {
                if fields.get("namespace").is_some_and(|v| v.is_string())
                    && let Some(code) = fields.get("code").and_then(|v| v.as_str())
                {
                    codes.insert(code.to_owned());
                }
                for value in fields.values() {
                    walk(value, codes, depth + 1)?;
                }
            }
            serde_json::Value::Array(items) => {
                for value in items {
                    walk(value, codes, depth + 1)?;
                }
            }
            _ => {}
        }
        if codes.len() > 65_536 {
            return Err(ProposalError::Budget);
        }
        Ok(())
    }
    let value = serde_json::to_value(bundle).map_err(|_| ProposalError::Invalid)?;
    let mut codes = BTreeSet::new();
    walk(&value, &mut codes, 0)?;
    Ok(codes.into_iter().collect())
}
