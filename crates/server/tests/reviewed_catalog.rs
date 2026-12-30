#[path = "../../../tests/support/review.rs"]
mod fixture;
use openmis_domain::{
    catalog::{CatalogError, CatalogRelease},
    proposal::{self, Proposal, ProposalState, ReviewDecision, ReviewEvidence, VerificationState},
};
use sha2::{Digest, Sha256};
fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn approved() -> (Proposal, CatalogRelease) {
    let (mut p, _, a) = fixture::fixture_proposal();
    let (_, source, _) = fixture::catalog::fixture();
    p.state = ProposalState::Approved;
    p.review_evidence = vec![ReviewEvidence {
        authority_id: a.id,
        source_repository: a.repository.clone(),
        reviewer_id: "fixture-maintainer".into(),
        decision: ReviewDecision::Approved,
        candidate_revision: p.candidate.revision.clone(),
        candidate_digest: p.candidate.digest.clone(),
        base_schema_release_ids: p.candidate.bases.iter().map(|b| b.id.clone()).collect(),
        evidence_uri: format!("{}/pull/3#pullrequestreview-7", a.repository),
        verification_state: VerificationState::Verified,
        verified_at_unix_micros: Some(100),
        policy_revision: a.revision,
    }];
    (p, source)
}
#[test]
fn publication_retains_original_content_and_authorities_without_rewriting_source_claims() {
    let (p, source) = approved();
    let release = CatalogRelease::reviewed(&p, std::slice::from_ref(&source), true, hash).unwrap();
    let origin = release.reviewed_origin().unwrap();
    assert_eq!(
        release.content_digest(),
        hash(&proposal::canonical_bundle(&p.draft.candidate_bundle).unwrap())
    );
    assert_eq!(release.package_id(), p.draft.candidate_bundle.package.id.0);
    assert_eq!(release.version(), p.draft.candidate_bundle.package.version);
    assert_eq!(origin.proposal_id, p.id);
    assert_eq!(origin.proposer_id, p.proposer_id);
    assert_eq!(origin.candidate, p.candidate);
    assert_eq!(origin.review_evidence, p.review_evidence);
    assert_eq!(
        release.authority_repositories(),
        source.authority_repositories()
    );
    let descendants = proposal::derive_lineage(std::slice::from_ref(&release), &[], None).unwrap();
    assert!(descendants.release_ids.contains(&source.id().into()));
    assert!(descendants.release_ids.contains(&release.id().into()));
    assert_eq!(descendants.authority_ids, p.lineage.authority_ids);
    let mut later = p.clone();
    later.revision = "resource-2".into();
    later.review_evidence[0].verified_at_unix_micros = Some(200);
    let again = CatalogRelease::reviewed(&later, &[source], true, hash).unwrap();
    assert_ne!(again, release);
    assert!(release.same_reviewed_content(&again));
    assert_eq!(
        release.reviewed_origin().unwrap().review_evidence[0].verified_at_unix_micros,
        Some(100)
    );
}
#[test]
fn inconsistent_approval_content_bases_or_authorities_cannot_form_a_reviewed_release() {
    let (p, source) = approved();
    let attempt =
        |p: &Proposal| CatalogRelease::reviewed(p, std::slice::from_ref(&source), true, hash);
    let mut invalid = p.clone();
    invalid.state = ProposalState::Draft;
    assert_eq!(attempt(&invalid), Err(CatalogError::Authority));
    let mut invalid = p.clone();
    invalid
        .draft
        .candidate_bundle
        .package
        .name
        .push_str(" changed");
    assert_eq!(attempt(&invalid), Err(CatalogError::Identity));
    for changed in [
        "base",
        "candidate",
        "repository",
        "authority",
        "decision",
        "verification",
    ] {
        let mut invalid = p.clone();
        let fact = &mut invalid.review_evidence[0];
        match changed {
            "base" => fact.base_schema_release_ids.clear(),
            "candidate" => fact.candidate_digest = "0".repeat(64),
            "repository" => fact.source_repository = "https://example.invalid/another/repo".into(),
            "authority" => fact.authority_id = "local-administrator".into(),
            "decision" => fact.decision = ReviewDecision::Pending,
            "verification" => fact.verification_state = VerificationState::Unavailable,
            _ => unreachable!(),
        }
        assert_eq!(attempt(&invalid), Err(CatalogError::Authority), "{changed}");
    }
}
#[test]
fn source_repositories_remain_separate_in_multi_authority_compositions() {
    let (mut p, source) = approved();
    let (mut manifest, _, doc) = fixture::catalog::fixture();
    let mut b: openmis_domain::metadata::bundle::ModelBundle = serde_json::from_str(&doc).unwrap();
    b.package.id.0 = "org.openmis.fixtures.other".into();
    b.provenance.source_uri = "https://example.invalid/other/maintainers".into();
    let digest = hash(&serde_json::to_vec(&b).unwrap());
    manifest.authorities[0].id = "other-maintainers".into();
    manifest.authorities[0].repository = b.provenance.source_uri.clone();
    manifest.releases[0].package_id = b.package.id.0.clone();
    manifest.releases[0].source_repository = b.provenance.source_uri.clone();
    manifest.releases[0].content_digest = digest.clone();
    manifest.releases[0].authority_ids = vec!["other-maintainers".into()];
    let other = CatalogRelease::supplied(&manifest, &manifest.releases[0], &b, &digest).unwrap();
    p.lineage = proposal::derive_lineage(
        std::slice::from_ref(&source),
        std::slice::from_ref(&other),
        None,
    )
    .unwrap();
    let mut fact = p.review_evidence[0].clone();
    fact.authority_id = "other-maintainers".into();
    fact.source_repository = b.provenance.source_uri.clone();
    p.review_evidence.push(fact);
    let release = CatalogRelease::reviewed(&p, &[source.clone(), other], true, hash).unwrap();
    assert_eq!(
        release
            .authority_repositories()
            .get("quality-maintainers")
            .unwrap(),
        source.source_repository()
    );
    assert_eq!(
        release
            .authority_repositories()
            .get("other-maintainers")
            .unwrap(),
        &b.provenance.source_uri
    );
    assert_eq!(release.source_repositories().len(), 2);
    openmis_server::review::authority::AuthorityBindings::from_releases(&[source, release])
        .unwrap();
}
