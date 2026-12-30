//! Candidate content/base identity is distinct from mutable proposal metadata.
#[path = "../../../tests/support/catalog.rs"]
mod fixture;
use openmis_domain::proposal::{self, ProposalDraft};
use serde_json::json;
use sha2::{Digest, Sha256};
fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn draft() -> ProposalDraft {
    let (_, release, document) = fixture::fixture();
    serde_json::from_value(json!({"title":"Quality note","rationale":"Collect context","base_schema_release_ids":[release.id()],"candidate_bundle":serde_json::from_str::<serde_json::Value>(&document).unwrap()})).unwrap()
}
#[test]
fn title_rationale_and_object_key_order_do_not_change_candidate_identity() {
    let (_, release, _) = fixture::fixture();
    let mut draft = draft();
    let first = proposal::candidate_identity(&draft, std::slice::from_ref(&release), hash).unwrap();
    draft.title = "Reworded title".into();
    draft.rationale = "More explanation".into();
    assert_eq!(
        proposal::candidate_identity(&draft, std::slice::from_ref(&release), hash).unwrap(),
        first
    );
    let text = serde_json::to_string_pretty(&draft).unwrap();
    let parsed = serde_json::from_str(&text).unwrap();
    assert_eq!(
        proposal::candidate_identity(&parsed, &[release], hash).unwrap(),
        first
    );
}
#[test]
fn changed_content_or_bases_requires_fresh_review_and_unknown_bases_fail() {
    let (_, release, _) = fixture::fixture();
    let mut draft = draft();
    let first = proposal::candidate_identity(&draft, std::slice::from_ref(&release), hash).unwrap();
    draft
        .candidate_bundle
        .package
        .description
        .r#default
        .push_str(" changed");
    assert_ne!(
        proposal::candidate_identity(&draft, std::slice::from_ref(&release), hash).unwrap(),
        first
    );
    draft.base_schema_release_ids = vec!["schema:unavailable".into()];
    assert!(proposal::candidate_identity(&draft, &[release], hash).is_err());
}
#[test]
fn governed_lineage_survives_renaming_and_base_replacement() {
    let (_, release, _) = fixture::fixture();
    let prior = proposal::SourceLineage {
        release_ids: vec!["governed-original-release".into()],
        authority_ids: vec!["original-maintainers".into()],
    };
    let lineage =
        proposal::derive_lineage(std::slice::from_ref(&release), &[], Some(&prior)).unwrap();
    assert_eq!(
        lineage.authority_ids,
        vec!["original-maintainers", "quality-maintainers"]
    );
    assert!(
        lineage
            .release_ids
            .contains(&"governed-original-release".into())
    );
    let mut renamed = draft();
    renamed.candidate_bundle.package.id.0 = "org.local.renamed".into();
    assert!(proposal::candidate_identity(&renamed, &[release], hash).is_ok());
    assert!(
        lineage
            .authority_ids
            .contains(&"original-maintainers".into())
    );
}
#[test]
fn client_supplied_approval_and_unbounded_drafts_are_rejected() {
    let mut value = serde_json::to_value(draft()).unwrap();
    value["approved"] = json!(true);
    assert!(serde_json::from_value::<ProposalDraft>(value).is_err());
    let mut draft = draft();
    draft.rationale = "x".repeat(65_537);
    let (_, release, _) = fixture::fixture();
    assert!(proposal::candidate_identity(&draft, &[release], hash).is_err());
}
