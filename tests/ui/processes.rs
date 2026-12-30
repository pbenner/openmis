//! T057: execute the real steward screens, with no packaging task in the product flow.
#[path = "../support/governance.rs"]
mod support;

#[test]
fn steward_discovers_supplied_metadata_and_publishes_explicit_node_bindings() {
    let r = support::run("processes", "steward-catalog-and-composition", true);
    assert_eq!(r["preparation_steps_required"], serde_json::json!([]));
    assert_eq!(r["displayed_terms"]["composition"], "Data model");
    assert_eq!(
        r["displayed_terms"]["reusable_definitions"],
        "Metadata model"
    );
    assert_eq!(
        r["displayed_terms"]["workflow_definition"],
        "Process definition"
    );
    assert!(r["catalog"]["source_visible"].as_bool().unwrap());
    assert!(r["catalog"]["revision_visible"].as_bool().unwrap());
    assert!(r["catalog"]["authority_visible"].as_bool().unwrap());
    for node in r["published"]["nodes"].as_array().unwrap() {
        assert_eq!(node["visible_bindings"], node["stored_bindings"]);
        assert_eq!(node["constraints_weakened"], false);
    }
    assert!(!r["published"]["nodes"].as_array().unwrap().is_empty());
    assert_eq!(r["workflow_only_edit"]["source_review_required"], false);
    assert_eq!(
        r["catalog_upgrade"]["before_binding"],
        r["catalog_upgrade"]["after_binding"]
    );
}

#[test]
fn steward_proposal_export_preserves_edits_and_cannot_imply_local_source_approval() {
    let r = support::run("processes", "steward-proposal-and-review", true);
    assert_eq!(r["proposal"]["active"], false);
    assert_eq!(r["pending_definition_selectable_for_data_entry"], false);
    assert_eq!(r["local_approval_control_present"], false);
    assert_eq!(
        r["download"]["candidate_digest"],
        r["proposal"]["candidate_digest"]
    );
    assert_eq!(r["external_submission_sent"], false);
    for failure in ["validation", "network", "conflict", "review_unavailable"] {
        assert_eq!(
            r["failures"][failure]["authorized_inputs_before"],
            r["failures"][failure]["authorized_inputs_after"]
        );
        assert_eq!(r["failures"][failure]["success_shown"], false);
        assert!(
            !r["failures"][failure]["message"]
                .as_str()
                .unwrap()
                .is_empty()
        );
    }
    assert_eq!(r["pending_operation"]["success_shown"], false);
    assert_eq!(
        r["approved"]["authority_displayed"],
        r["approved"]["verified_authority"]
    );
    assert_eq!(
        r["previous_revision"]["before"],
        r["previous_revision"]["after"]
    );
}
