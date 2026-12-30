//! Source-review authority and revision invariants, observed through real services.
use super::support::run;

#[test]
fn g01_g02_g12_g13_catalog_composition_and_process_revision_rules() {
    let r = run(
        "process-composition",
        "catalog-and-process-revisions",
        false,
    );
    assert_eq!(r["catalog"]["bam_available_without_preparation"], true);
    assert_eq!(
        r["catalog"]["definitions_available_before_activation"],
        true
    );
    assert!(!r["process"]["nodes"].as_array().unwrap().is_empty());
    for node in r["process"]["nodes"].as_array().unwrap() {
        assert!(node["inputs"].is_array() && node["outputs"].is_array());
        assert!(node["required_properties"].is_array() && node["depends_on"].is_array());
        assert_eq!(node["unresolved_bindings"], serde_json::json!([]));
    }
    assert_eq!(
        r["before"]["native_definitions"],
        r["after"]["native_definitions"]
    );
    assert_eq!(r["process"]["metadata_review_requested"], false);
    assert_eq!(
        r["before"]["published_process"],
        r["after"]["published_process"]
    );
    assert_eq!(r["pending_dependency"]["draft_preview"], "allowed");
    assert_eq!(r["pending_dependency"]["publish"], "blocked");
    assert_eq!(r["pending_dependency"]["data_entry"], "blocked");
    for field in [
        "cyclic_graph",
        "duplicate_node",
        "missing_node",
        "undeclared_catalog",
        "unknown_property",
        "hidden_definition_change",
    ] {
        assert_eq!(r["invalid_processes"][field]["outcome"], "rejected");
    }
}

#[test]
fn g03_g04_g05_g08_raw_bundles_and_self_attested_approvals_cannot_activate() {
    let r = run(
        "schema-review-bypass-and-revision-change",
        "approval-bypass",
        false,
    );
    for attempt in [
        "raw_bundle",
        "approved_flag",
        "caller_authority",
        "caller_reviewer",
        "local_admin",
        "pending",
        "rejected",
        "changes_requested",
        "wrong_repository",
        "untrusted_reviewer",
    ] {
        let a = &r["attempts"][attempt];
        assert!(matches!(
            a["status"].as_u64(),
            Some(400 | 403 | 409 | 412 | 422)
        ));
        assert_eq!(a["native_before"], a["native_after"]);
        assert_eq!(a["catalog_before"], a["catalog_after"]);
        assert_eq!(a["completed_activation_operations"], 0);
    }
    assert_eq!(r["proposal"]["active"], false);
    assert_eq!(r["review_package"]["external_submission_sent"], false);
    assert_eq!(
        r["review_package"]["candidate_digest"],
        r["proposal"]["candidate_digest"]
    );
    assert_eq!(r["review_package"]["bases"], r["proposal"]["bases"]);
    assert!(
        r["review_package"]["contribution_artifact_bytes"]
            .as_u64()
            .unwrap()
            > 0
    );
}

#[test]
fn g07_review_refresh_preserves_candidate_but_content_and_base_edits_invalidate_approval() {
    let r = run(
        "schema-review-bypass-and-revision-change",
        "candidate-and-resource-revisions",
        false,
    );
    let before = &r["approved"];
    let refreshed = &r["review_refreshed"];
    assert_ne!(before["resource_revision"], refreshed["resource_revision"]);
    assert_eq!(
        before["candidate_revision"],
        refreshed["candidate_revision"]
    );
    assert_eq!(before["candidate_digest"], refreshed["candidate_digest"]);
    assert_eq!(refreshed["status"], "approved");
    assert_eq!(r["historical_resource_snapshot"], *before);
    for change in ["content_edit", "base_edit"] {
        let after = &r[change];
        assert_ne!(after["candidate_revision"], before["candidate_revision"]);
        assert_ne!(after["status"], "approved");
        assert_eq!(after["old_approval_activation"], "blocked");
    }
    // The digest identifies bundle bytes; candidate_revision also binds bases.
    // A base-only edit invalidates approval without changing identical content.
    assert_ne!(
        r["content_edit"]["candidate_digest"],
        before["candidate_digest"]
    );
    assert_eq!(
        r["base_edit"]["candidate_digest"],
        before["candidate_digest"]
    );
    assert_ne!(r["base_edit"]["bases"], before["bases"]);
    assert_eq!(r["stale_resource_update"]["http_status"], 412);
    assert_eq!(
        r["before"]["native_definitions"],
        r["after"]["native_definitions"]
    );
}

#[test]
fn g09_g10_g11_verification_outages_and_inherited_multi_authority_policy() {
    let r = run("schema-proposal-review", "authority-policy", false);
    for attempt in [
        "outage",
        "revoked",
        "expired",
        "changed_policy",
        "one_of_two_approvals",
        "renamed_bam_extension",
    ] {
        assert_eq!(r["attempts"][attempt]["activation"], "blocked");
        assert_eq!(
            r["attempts"][attempt]["existing_approved_process_usable"],
            true
        );
    }
    let authorities = r["cross_provider"]["required_authorities"]
        .as_array()
        .unwrap();
    assert_eq!(authorities.len(), 2);
    assert_eq!(
        r["cross_provider"]["verified_authorities"]
            .as_array()
            .unwrap(),
        authorities
    );
    assert_eq!(r["cross_provider"]["approval"], "approved");
    assert_eq!(
        r["renamed"]["required_authorities"],
        r["parent"]["required_authorities"]
    );
    assert_eq!(
        r["before"]["research_records"],
        r["after"]["research_records"]
    );
}
