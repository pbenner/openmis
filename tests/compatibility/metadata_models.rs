//! T056: native metadata activation and unchanged historical process bindings.
#[path = "../contracts/schema_governance.rs"]
mod governance;
#[path = "../support/governance.rs"]
mod support;

#[test]
fn g06_g14_approved_activation_is_atomic_and_compatible_across_native_handback() {
    let r = support::run(
        "approved-schema-update-and-conflicts",
        "native-metadata-activation",
        false,
    );
    assert_eq!(r["approved"]["operation_state"], "completed");
    assert_eq!(
        r["approved"]["candidate_digest"],
        r["applied"]["candidate_digest"]
    );
    assert_eq!(r["approved"]["bases"], r["applied"]["bases"]);
    assert!(
        !r["applied"]["verified_review_evidence"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    for field in [
        "types",
        "properties",
        "assignments",
        "vocabularies",
        "terms",
        "behaviors",
    ] {
        assert!(!r["comparisons"][field]["native"].is_null());
        assert_eq!(
            r["comparisons"][field]["native"],
            r["comparisons"][field]["openmis"]
        );
    }
    for fault in [
        "stale_preview",
        "permission_revoked",
        "approval_revoked",
        "candidate_changed",
        "in_use_term_removal",
        "incompatible_datatype",
        "required_value_missing",
        "participant_prepare_failure",
    ] {
        assert_eq!(r["rejected"][fault]["outcome"], "blocked");
        assert_eq!(
            r["rejected"][fault]["before"],
            r["rejected"][fault]["after"]
        );
    }
    for fault in [
        "before_commit_decision",
        "after_commit_decision",
        "after_native_commit",
    ] {
        let recovery = &r["recovery"][fault];
        assert_eq!(recovery["partial_catalog_visible"], false);
        assert_eq!(recovery["partial_native_model_visible"], false);
        assert_eq!(recovery["unresolved_participants"], 0);
        assert_eq!(recovery["duplicate_publications"], 0);
    }
    assert_eq!(r["reapply"]["outcome"], "no_change");
    assert_eq!(
        r["before"]["research_records"],
        r["after"]["research_records"]
    );
    assert_eq!(r["before"]["native_history"], r["after"]["native_history"]);
    assert_eq!(
        r["before"]["published_processes"],
        r["after"]["published_processes"]
    );
}

#[test]
fn an_independent_provider_uses_the_same_catalog_review_and_activation_interfaces() {
    let r = support::run("second-schema-provider", "independent-provider", false);
    assert_ne!(r["provider"], "bam");
    assert_eq!(r["provider_specific_server_branch"], false);
    assert_eq!(r["catalog"]["available_before_activation"], true);
    assert_eq!(r["pending_activation"], "blocked");
    assert_eq!(r["approved_activation"], "completed");
    assert_eq!(r["native_readback"], r["openmis_readback"]);
    assert!(!r["native_readback"].as_object().unwrap().is_empty());
}
