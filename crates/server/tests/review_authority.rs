//! Source verification fixtures are application inputs, never client approvals.
#[path = "../../../tests/support/review.rs"]
mod fixture;
use fixture::fixture_proposal;
use openmis_domain::proposal::{self, ProposalState, ReviewDecision};
use openmis_server::review::{
    authority::{AuthorityRegistry, ReviewAuthority, ReviewMode},
    verifier::{ReviewError, SourceDecision, SourceReviewer, Verifier},
};
use std::sync::{
    Arc,
    atomic::{AtomicU8, Ordering},
};

struct Source(Arc<AtomicU8>);
impl SourceReviewer for Source {
    async fn check(
        &self,
        _authority: &ReviewAuthority,
        _candidate: &proposal::CandidateIdentity,
        _uri: &str,
    ) -> Result<SourceDecision, ReviewError> {
        match self.0.load(Ordering::SeqCst) {
            0 => Ok(SourceDecision {
                reviewer_id: "github-user:42".into(),
                decision: ReviewDecision::Approved,
            }),
            1 => Ok(SourceDecision {
                reviewer_id: "github-user:42".into(),
                decision: ReviewDecision::ChangesRequested,
            }),
            2 => Err(ReviewError::Unavailable),
            _ => Err(ReviewError::Rejected),
        }
    }
}
#[tokio::test]
async fn exact_review_is_bound_to_candidate_policy_and_fresh_observation() {
    let (proposal, bindings, policy) = fixture_proposal();
    let uri = format!("{}/pull/7#pullrequestreview-11", policy.repository);
    let registry = AuthorityRegistry::new(vec![policy.clone()], ReviewMode::Fixture).unwrap();
    let verifier = Verifier::new(registry, Source(Arc::new(AtomicU8::new(0))));
    let report = verifier
        .verify(
            &proposal,
            &bindings,
            std::slice::from_ref(&uri),
            1_000_000_000,
        )
        .await
        .unwrap();
    assert!(report.approved());
    assert_eq!(
        report.facts()[0].candidate_revision,
        proposal.candidate.revision
    );
    assert!(
        verifier
            .fresh_approval(&proposal, &bindings, report.facts(), 1_100_000_000)
            .is_ok()
    );
    assert!(
        verifier
            .fresh_approval(&proposal, &bindings, report.facts(), 1_300_000_001)
            .is_err()
    );
    assert!(
        verifier
            .fresh_approval(&proposal, &bindings, report.facts(), 999_999_999)
            .is_err()
    );
    let mut changed = proposal.clone();
    changed.candidate.revision = "candidate:changed".into();
    assert!(
        verifier
            .fresh_approval(&changed, &bindings, report.facts(), 1_100_000_000)
            .is_err()
    );
    let mut new_policy = policy;
    new_policy.revision = "verified-policy-2".into();
    let newer = Verifier::new(
        AuthorityRegistry::new(vec![new_policy], ReviewMode::Fixture).unwrap(),
        Source(Arc::new(AtomicU8::new(0))),
    );
    assert!(
        newer
            .fresh_approval(&proposal, &bindings, report.facts(), 1_100_000_000)
            .is_err()
    );
}
#[tokio::test]
async fn unavailable_revoked_and_foreign_review_never_approve_or_rewrite_existing_work() {
    let (mut proposal, bindings, policy) = fixture_proposal();
    let uri = format!("{}/pull/7#pullrequestreview-11", policy.repository);
    let state = Arc::new(AtomicU8::new(0));
    let verifier = Verifier::new(
        AuthorityRegistry::new(vec![policy.clone()], ReviewMode::Fixture).unwrap(),
        Source(state.clone()),
    );
    let first = verifier
        .verify(
            &proposal,
            &bindings,
            std::slice::from_ref(&uri),
            1_000_000_000,
        )
        .await
        .unwrap();
    proposal.state = ProposalState::Approved;
    proposal.review_evidence = first.facts().to_vec();
    let before = proposal.clone();
    for value in [1, 2, 3] {
        state.store(value, Ordering::SeqCst);
        let next = verifier
            .verify(
                &proposal,
                &bindings,
                std::slice::from_ref(&uri),
                1_000_000_001,
            )
            .await
            .unwrap();
        assert!(!next.approved());
        assert_eq!(proposal, before);
    }
    let foreign = format!("{}/other/pull/7#pullrequestreview-11", policy.repository);
    assert!(
        verifier
            .verify(&proposal, &bindings, &[foreign], 1_000_000_001)
            .await
            .is_err()
    );
    let missing = verifier
        .verify(&proposal, &bindings, &[], 1_000_000_001)
        .await
        .unwrap();
    assert!(!missing.approved());
}
#[test]
fn fixture_policies_traversal_and_ambiguous_authorities_are_not_production_configuration() {
    let (_, _, policy) = fixture_proposal();
    assert!(AuthorityRegistry::new(vec![policy.clone()], ReviewMode::Production).is_err());
    assert!(
        AuthorityRegistry::new(vec![policy.clone(), policy.clone()], ReviewMode::Fixture).is_err()
    );
    let mut invalid = policy;
    invalid.bundle_path = "../candidate.json".into();
    assert!(AuthorityRegistry::new(vec![invalid], ReviewMode::Fixture).is_err());
}

#[test]
fn production_repository_cannot_delegate_its_review_api_to_an_impostor() {
    let (_, _, mut policy) = fixture_proposal();
    policy.repository = "https://github.com/bamresearch/bam-masterdata".into();
    policy.api_base = "https://api.github.com/".into();
    policy.fixture_only = false;
    assert!(AuthorityRegistry::new(vec![policy.clone()], ReviewMode::Production).is_ok());
    for api in [
        "https://example.invalid/",
        "https://api.github.com:8443/",
        "https://api.github.com/untrusted/",
        "https://api.github.com/?proxy=example.invalid",
    ] {
        let mut substituted = policy.clone();
        substituted.api_base = api.into();
        assert!(AuthorityRegistry::new(vec![substituted], ReviewMode::Production).is_err());
    }
    let config = serde_json::json!({"authorities":[policy]});
    assert!(
        AuthorityRegistry::from_json(config.to_string().as_bytes(), ReviewMode::Production).is_ok()
    );
    let mut invalid = config;
    invalid["approve_all"] = true.into();
    assert!(
        AuthorityRegistry::from_json(invalid.to_string().as_bytes(), ReviewMode::Production)
            .is_err()
    );
}
