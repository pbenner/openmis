//! Fresh source facts, exact candidate identity and every affected authority.
use super::authority::{AuthorityBindings, AuthorityRegistry, ReviewAuthority};
use openmis_domain::proposal::{
    CandidateIdentity, Proposal, ProposalState, ReviewDecision, ReviewEvidence, VerificationState,
};
use std::{collections::BTreeSet, future::Future, time::Duration};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewError {
    Configuration,
    Invalid,
    Rejected,
    Unavailable,
    Capacity,
    Stale,
}
pub struct SourceDecision {
    pub reviewer_id: String,
    pub decision: ReviewDecision,
}
/// A registered integration checks source-maintainer identity, exact artifact,
/// bases and current revocation state before returning this source observation.
pub trait SourceReviewer: Send + Sync {
    fn check(
        &self,
        authority: &ReviewAuthority,
        candidate: &CandidateIdentity,
        uri: &str,
    ) -> impl Future<Output = Result<SourceDecision, ReviewError>> + Send;
}
pub struct ReviewReport {
    facts: Vec<ReviewEvidence>,
    state: ProposalState,
}
impl ReviewReport {
    pub fn facts(&self) -> &[ReviewEvidence] {
        &self.facts
    }
    pub fn state(&self) -> ProposalState {
        self.state
    }
    pub fn approved(&self) -> bool {
        self.state == ProposalState::Approved
    }
}
pub struct Verifier<S> {
    registry: AuthorityRegistry,
    source: S,
}
impl<S: SourceReviewer> Verifier<S> {
    pub fn new(registry: AuthorityRegistry, source: S) -> Self {
        Self { registry, source }
    }
    pub fn registry(&self) -> &AuthorityRegistry {
        &self.registry
    }
    pub fn mode(&self) -> super::authority::ReviewMode {
        self.registry.mode()
    }
    /// The coordinator checks this conservative deadline again at its durable
    /// decision, so slow participant preparation cannot outlive source evidence.
    pub fn fresh_until(
        &self,
        proposal: &Proposal,
        bindings: &AuthorityBindings,
        facts: &[ReviewEvidence],
        now: i64,
    ) -> Result<i64, ReviewError> {
        self.fresh_approval(proposal, bindings, facts, now)?;
        facts
            .iter()
            .map(|fact| {
                let policy = self
                    .registry
                    .policy(&fact.authority_id)
                    .ok_or(ReviewError::Rejected)?;
                fact.verified_at_unix_micros
                    .ok_or(ReviewError::Stale)?
                    .checked_add(i64::from(policy.freshness_seconds) * 1_000_000)
                    .ok_or(ReviewError::Stale)
            })
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .min()
            .ok_or(ReviewError::Rejected)
    }
    pub async fn verify(
        &self,
        proposal: &Proposal,
        bindings: &AuthorityBindings,
        uris: &[String],
        now: i64,
    ) -> Result<ReviewReport, ReviewError> {
        self.registry.check(proposal, bindings)?;
        if now < 0
            || uris.len() > 128
            || uris.iter().any(|u| u.len() > 2048)
            || uris.iter().collect::<BTreeSet<_>>().len() != uris.len()
        {
            return Err(ReviewError::Invalid);
        }
        for uri in uris {
            if !proposal.lineage.authority_ids.iter().any(|id| {
                self.registry
                    .policy(id)
                    .is_some_and(|a| a.review_reference(uri).is_ok())
            }) {
                return Err(ReviewError::Rejected);
            }
        }
        tokio::time::timeout(Duration::from_secs(60), async {
            let mut facts = Vec::new();
            for id in &proposal.lineage.authority_ids {
                let authority = self.registry.policy(id).ok_or(ReviewError::Unavailable)?;
                let matching: Vec<_> = uris
                    .iter()
                    .filter(|uri| authority.review_reference(uri).is_ok())
                    .collect();
                if facts.len() + matching.len().max(1) > 256 {
                    return Err(ReviewError::Capacity);
                }
                if matching.is_empty() {
                    facts.push(fact(
                        authority,
                        &proposal.candidate,
                        &authority.repository,
                        None,
                        VerificationState::Unverified,
                        None,
                    ));
                }
                for uri in matching {
                    let observed = self.source.check(authority, &proposal.candidate, uri).await;
                    let (decision, verification, verified) = match observed {
                        Ok(decision)
                            if !decision.reviewer_id.is_empty()
                                && decision.reviewer_id.len() <= 512 =>
                        {
                            (Some(decision), VerificationState::Verified, Some(now))
                        }
                        Err(ReviewError::Unavailable | ReviewError::Capacity) => {
                            (None, VerificationState::Unavailable, None)
                        }
                        _ => (None, VerificationState::Unverified, None),
                    };
                    facts.push(fact(
                        authority,
                        &proposal.candidate,
                        uri,
                        decision,
                        verification,
                        verified,
                    ));
                }
            }
            let state = if self.fresh_approval(proposal, bindings, &facts, now).is_ok() {
                ProposalState::Approved
            } else if facts.iter().any(|f| {
                f.verification_state == VerificationState::Verified
                    && f.decision == ReviewDecision::Rejected
            }) {
                ProposalState::Rejected
            } else if facts.iter().any(|f| {
                f.verification_state == VerificationState::Verified
                    && f.decision == ReviewDecision::ChangesRequested
            }) {
                ProposalState::ChangesRequested
            } else {
                ProposalState::InReview
            };
            Ok(ReviewReport { facts, state })
        })
        .await
        .map_err(|_| ReviewError::Unavailable)?
    }
    /// Activation uses fresh re-verification as well as this bounded snapshot
    /// check. Old successful observations never authorize an unavailable source.
    pub fn fresh_approval(
        &self,
        proposal: &Proposal,
        bindings: &AuthorityBindings,
        facts: &[ReviewEvidence],
        now: i64,
    ) -> Result<(), ReviewError> {
        self.registry.check(proposal, bindings)?;
        if facts.is_empty() || facts.len() > 256 || now < 0 {
            return Err(ReviewError::Rejected);
        }
        let mut covered = BTreeSet::new();
        let mut references = BTreeSet::new();
        let expected: BTreeSet<_> = proposal
            .candidate
            .bases
            .iter()
            .map(|b| b.id.as_str())
            .collect();
        for fact in facts {
            let policy = self
                .registry
                .policy(&fact.authority_id)
                .ok_or(ReviewError::Rejected)?;
            let verified = fact.verified_at_unix_micros.ok_or(ReviewError::Stale)?;
            let age = now.checked_sub(verified).ok_or(ReviewError::Stale)?;
            if age < 0 || age > i64::from(policy.freshness_seconds) * 1_000_000 {
                return Err(ReviewError::Stale);
            }
            if fact.verification_state != VerificationState::Verified
                || fact.decision != ReviewDecision::Approved
                || fact.policy_revision != policy.revision
                || fact.source_repository != policy.repository
                || fact.candidate_revision != proposal.candidate.revision
                || fact.candidate_digest != proposal.candidate.digest
                || fact.reviewer_id.is_empty()
                || fact
                    .base_schema_release_ids
                    .iter()
                    .map(String::as_str)
                    .collect::<BTreeSet<_>>()
                    != expected
                || fact.base_schema_release_ids.len() != expected.len()
                || !references.insert((&fact.authority_id, &fact.evidence_uri))
                || policy.review_reference(&fact.evidence_uri).is_err()
            {
                return Err(ReviewError::Rejected);
            }
            covered.insert(fact.authority_id.as_str());
        }
        if covered
            != proposal
                .lineage
                .authority_ids
                .iter()
                .map(String::as_str)
                .collect()
        {
            return Err(ReviewError::Rejected);
        }
        Ok(())
    }
}
fn fact(
    authority: &ReviewAuthority,
    candidate: &CandidateIdentity,
    uri: &str,
    decision: Option<SourceDecision>,
    verification_state: VerificationState,
    verified_at_unix_micros: Option<i64>,
) -> ReviewEvidence {
    let observed = decision.unwrap_or(SourceDecision {
        reviewer_id: "unverified".into(),
        decision: ReviewDecision::Pending,
    });
    ReviewEvidence {
        authority_id: authority.id.clone(),
        source_repository: authority.repository.clone(),
        reviewer_id: observed.reviewer_id,
        decision: observed.decision,
        candidate_revision: candidate.revision.clone(),
        candidate_digest: candidate.digest.clone(),
        base_schema_release_ids: candidate.bases.iter().map(|b| b.id.clone()).collect(),
        evidence_uri: uri.into(),
        verification_state,
        verified_at_unix_micros,
        policy_revision: authority.revision.clone(),
    }
}
