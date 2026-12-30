//! Reviewed release identity. This constructor checks internal consistency;
//! registered source verification and atomic publication remain required gates.
use super::*;
use crate::proposal::{
    self, CandidateIdentity, Proposal, ProposalState, ReviewDecision, ReviewEvidence,
    SourceLineage, VerificationState,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewedOrigin {
    pub proposal_id: String,
    pub proposal_resource_revision: String,
    pub candidate: CandidateIdentity,
    pub lineage: SourceLineage,
    pub authority_repositories: BTreeMap<String, String>,
    pub proposer_id: String,
    pub review_evidence: Vec<ReviewEvidence>,
    pub fixture_only: bool,
}
impl CatalogRelease {
    pub fn reviewed_manifest(&self) -> Option<serde_json::Value> {
        self.reviewed_origin.as_ref().map(|origin|serde_json::json!({"format":"openmis.reviewed-catalog/1","revision":self.policy_revision,"origin":origin}))
    }
    /// Trusted publication only. Passing serializable review facts does not
    /// authorize publication; the server must freshly verify all authorities.
    pub fn reviewed(
        record: &Proposal,
        sources: &[CatalogRelease],
        fixture_only: bool,
        hash: impl Fn(&[u8]) -> String,
    ) -> Result<Self, CatalogError> {
        if record.state != ProposalState::Approved
            || !identifier(&record.id)
            || !identifier(&record.revision)
            || !identifier(&record.proposer_id)
            || sources.is_empty()
            || sources.len() > 512
            || record.review_evidence.is_empty()
            || record.review_evidence.len() > 256
        {
            return Err(CatalogError::Authority);
        }
        let candidate = proposal::candidate_identity(&record.draft, sources, hash)
            .map_err(|_| CatalogError::Identity)?;
        if candidate != record.candidate {
            return Err(CatalogError::Identity);
        }
        let selected: BTreeSet<_> = sources.iter().map(|r| r.id().to_owned()).collect();
        if selected.len() != sources.len()
            || selected != record.lineage.release_ids.iter().cloned().collect()
            || selected.len() != record.lineage.release_ids.len()
        {
            return Err(CatalogError::Authority);
        }
        let mut repositories = BTreeMap::new();
        for source in sources {
            if source.reviewed_origin().is_some_and(|o| o.fixture_only) && !fixture_only {
                return Err(CatalogError::Authority);
            }
            for (id, repo) in source.authority_repositories() {
                if repositories
                    .insert(id, repo.clone())
                    .is_some_and(|old| old != repo)
                {
                    return Err(CatalogError::Authority);
                }
            }
        }
        let expected: BTreeSet<_> = record.lineage.authority_ids.iter().collect();
        if repositories.keys().collect::<BTreeSet<_>>() != expected
            || expected.len() != record.lineage.authority_ids.len()
        {
            return Err(CatalogError::Authority);
        }
        let bases: BTreeSet<_> = candidate.bases.iter().map(|b| &b.id).collect();
        let mut covered = BTreeSet::new();
        let mut references = BTreeSet::new();
        for fact in &record.review_evidence {
            if repositories.get(&fact.authority_id) != Some(&fact.source_repository)
                || fact.candidate_revision != candidate.revision
                || fact.candidate_digest != candidate.digest
                || fact.base_schema_release_ids.iter().collect::<BTreeSet<_>>() != bases
                || fact.base_schema_release_ids.len() != bases.len()
                || fact.decision != ReviewDecision::Approved
                || fact.verification_state != VerificationState::Verified
                || fact.verified_at_unix_micros.is_none_or(|t| t < 0)
                || !identifier(&fact.reviewer_id)
                || !identifier(&fact.policy_revision)
                || fact.evidence_uri.is_empty()
                || fact.evidence_uri.len() > 2048
                || !references.insert((&fact.authority_id, &fact.evidence_uri))
            {
                return Err(CatalogError::Authority);
            }
            covered.insert(&fact.authority_id);
        }
        if covered != expected {
            return Err(CatalogError::Authority);
        }
        let bundle = &record.draft.candidate_bundle;
        let primary = sources
            .iter()
            .min_by_key(|r| r.id())
            .ok_or(CatalogError::Identity)?;
        let origin = ReviewedOrigin {
            proposal_id: record.id.clone(),
            proposal_resource_revision: record.revision.clone(),
            candidate: candidate.clone(),
            lineage: record.lineage.clone(),
            authority_repositories: repositories,
            proposer_id: record.proposer_id.clone(),
            review_evidence: record.review_evidence.clone(),
            fixture_only,
        };
        Ok(Self {
            id: format!("schema:{}", candidate.digest),
            provider: primary.provider.clone(),
            package_id: bundle.package.id.0.clone(),
            generation: bundle.package.generation.clone(),
            version: bundle.package.version.clone(),
            source_repository: primary.source_repository.clone(),
            source_revision: candidate.revision.clone(),
            content_digest: candidate.digest,
            authority_ids: record.lineage.authority_ids.clone(),
            policy_revision: format!("reviewed:{}", candidate.revision),
            reviewed_origin: Some(origin),
        })
    }
    /// Later activations may have newer observations of the same reviewed
    /// candidate. Keep the first published origin immutable, and put the new
    /// observations on that activation's own provenance record.
    pub fn same_reviewed_content(&self, other: &Self) -> bool {
        match (&self.reviewed_origin, &other.reviewed_origin) {
            (Some(a), Some(b)) => {
                self.id == other.id
                    && a.candidate == b.candidate
                    && a.lineage == b.lineage
                    && a.authority_repositories == b.authority_repositories
                    && a.fixture_only == b.fixture_only
            }
            _ => false,
        }
    }
}
