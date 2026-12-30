#[path = "../../../tests/support/review.rs"]
mod fixture;
use fixture::catalog;
use openmis_domain::proposal::candidate_identity;
use openmis_server::review::{
    authority::{AuthorityRegistry, ReviewMode},
    package::{SourceArtifact, export},
};
use serde_json::Value;
use sha2::{Digest, Sha256};

#[test]
fn export_contains_exact_content_bases_diff_and_offline_source_instructions() {
    let (mut proposal, _, policy) = fixture::fixture_proposal();
    let (_, release, document) = catalog::fixture();
    proposal
        .draft
        .candidate_bundle
        .definitions
        .property_definitions[0]
        .label
        .r#default = "Measured quality".into();
    proposal.candidate = candidate_identity(&proposal.draft, std::slice::from_ref(&release), |b| {
        format!("{:x}", Sha256::digest(b))
    })
    .unwrap();
    let registry = AuthorityRegistry::new(vec![policy.clone()], ReviewMode::Fixture).unwrap();
    let result = export(
        &proposal,
        &[SourceArtifact {
            release: &release,
            document: &document,
        }],
        &registry,
    )
    .unwrap();
    let value = serde_json::to_value(&result).unwrap();
    assert_eq!(
        value["contribution_artifact"],
        serde_json::to_value(&proposal.draft.candidate_bundle).unwrap()
    );
    assert_eq!(
        value["proposal"]["candidate_digest"],
        proposal.candidate.digest
    );
    let changes = value["diff"].as_array().unwrap();
    assert!(changes.iter().any(|c| {
        c["kind"] == "update"
            && c["description"]
                .as_str()
                .unwrap()
                .contains("Measured quality")
    }));
    assert!(
        changes
            .iter()
            .all(|c| c.get("affected_record_count").is_none())
    );
    let instructions = value["source_submission_instructions"].to_string();
    for required in [
        &policy.repository,
        &policy.bundle_path,
        &policy.manifest_path,
        &proposal.candidate.revision,
        &proposal.candidate.digest,
    ] {
        assert!(instructions.contains(required));
    }
    assert!(instructions.contains("not assessed"));
    assert_eq!(
        result,
        export(
            &proposal,
            &[SourceArtifact {
                release: &release,
                document: &document
            }],
            &registry
        )
        .unwrap()
    );
}

#[test]
fn removals_duplicates_stale_identity_and_wrong_base_bytes_cannot_be_hidden() {
    let (mut proposal, _, policy) = fixture::fixture_proposal();
    let (_, release, document) = catalog::fixture();
    let registry = AuthorityRegistry::new(vec![policy], ReviewMode::Fixture).unwrap();
    proposal
        .draft
        .candidate_bundle
        .definitions
        .property_definitions
        .pop();
    assert!(
        export(
            &proposal,
            &[SourceArtifact {
                release: &release,
                document: &document
            }],
            &registry
        )
        .is_err()
    );
    proposal.candidate = candidate_identity(&proposal.draft, std::slice::from_ref(&release), |b| {
        format!("{:x}", Sha256::digest(b))
    })
    .unwrap();
    let value = serde_json::to_value(
        export(
            &proposal,
            &[SourceArtifact {
                release: &release,
                document: &document,
            }],
            &registry,
        )
        .unwrap(),
    )
    .unwrap();
    assert!(
        value["diff"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["kind"] == "conflict"
                && c["blocking"] == true
                && c["description"].as_str().unwrap().contains("Removed"))
    );
    assert!(export(&proposal, &[], &registry).is_err());
    assert!(
        export(
            &proposal,
            &[SourceArtifact {
                release: &release,
                document: "{}"
            }],
            &registry
        )
        .is_err()
    );
    let duplicate = proposal
        .draft
        .candidate_bundle
        .definitions
        .property_definitions[0]
        .clone();
    proposal
        .draft
        .candidate_bundle
        .definitions
        .property_definitions
        .push(duplicate);
    proposal.candidate = candidate_identity(&proposal.draft, std::slice::from_ref(&release), |b| {
        format!("{:x}", Sha256::digest(b))
    })
    .unwrap();
    assert!(
        export(
            &proposal,
            &[SourceArtifact {
                release: &release,
                document: &document
            }],
            &registry
        )
        .is_err()
    );
}

#[test]
fn stable_definition_keys_avoid_spurious_array_shift_changes_and_keep_order_changes_visible() {
    let (mut proposal, _, policy) = fixture::fixture_proposal();
    let (_, release, document) = catalog::fixture();
    let registry = AuthorityRegistry::new(vec![policy], ReviewMode::Fixture).unwrap();
    proposal
        .draft
        .candidate_bundle
        .definitions
        .property_definitions
        .reverse();
    proposal.candidate = candidate_identity(&proposal.draft, std::slice::from_ref(&release), |b| {
        format!("{:x}", Sha256::digest(b))
    })
    .unwrap();
    let value: Value = serde_json::to_value(
        export(
            &proposal,
            &[SourceArtifact {
                release: &release,
                document: &document,
            }],
            &registry,
        )
        .unwrap(),
    )
    .unwrap();
    let changes = value["diff"].as_array().unwrap();
    assert_eq!(changes.len(), 1);
    assert!(
        changes[0]["description"]
            .as_str()
            .unwrap()
            .contains("Order changed")
    );
}
