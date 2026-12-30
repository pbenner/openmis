//! Application-owned source-review fixture, with no external approval claim.
#[path = "catalog.rs"]
pub mod catalog;
use openmis_domain::proposal::{self, Proposal, ProposalDraft, ProposalState};
use openmis_server::review::authority::{AuthorityBindings, ReviewAuthority};
use sha2::{Digest, Sha256};
pub fn fixture_proposal() -> (Proposal, AuthorityBindings, ReviewAuthority) {
    let (manifest, release, document) = catalog::fixture();
    let draft = ProposalDraft {
        title: "Quality proposal".into(),
        rationale: "Review metadata".into(),
        base_schema_release_ids: vec![release.id().into()],
        candidate_bundle: serde_json::from_str(&document).unwrap(),
    };
    let candidate = proposal::candidate_identity(&draft, std::slice::from_ref(&release), |b| {
        format!("{:x}", Sha256::digest(b))
    })
    .unwrap();
    let lineage = proposal::derive_lineage(std::slice::from_ref(&release), &[], None).unwrap();
    let record = Proposal {
        id: "proposal-fixture".into(),
        revision: "resource-1".into(),
        draft,
        candidate,
        proposer_id: "steward".into(),
        lineage,
        state: ProposalState::Draft,
        review_evidence: vec![],
        edited_by: "steward".into(),
        updated_at_unix_micros: 0,
    };
    let policy = ReviewAuthority {
        id: "quality-maintainers".into(),
        repository: manifest.authorities[0].repository.clone(),
        revision: "verified-policy-1".into(),
        api_base: format!("{}/api/", manifest.authorities[0].repository),
        repository_id: 17,
        manifest_path: "candidate-identity.json".into(),
        bundle_path: "candidate.bundle.json".into(),
        require_merge: false,
        freshness_seconds: 300,
        timeout_seconds: 10,
        fixture_only: true,
    };
    (
        record,
        AuthorityBindings::from_releases(&[release]).unwrap(),
        policy,
    )
}
