//! T082: browser behavior against an approved, published seeded process.
#[path = "../support/forms.rs"]
mod support;

#[test]
fn researcher_creates_edits_and_links_records_from_a_published_process() {
    let r = support::run("guided-create-edit-link");
    for action in ["create", "edit", "semantic_reference", "parent_child"] {
        let observed = &r["actions"][action];
        assert_eq!(observed["operation_state"], "completed");
        assert!(!observed["record_id"].as_str().unwrap().is_empty());
        assert!(
            observed["native_readback"]
                .as_object()
                .is_some_and(|o| !o.is_empty())
        );
        assert_eq!(observed["expected"], observed["native_readback"]);
        assert_eq!(observed["return_context_preserved"], true);
    }
    assert_eq!(r["semantic_reference"]["creates_parent_child_edge"], false);
    assert_eq!(r["parent_child"]["creates_property_value"], false);
    assert_eq!(r["submission"]["revision"], r["process"]["revision"]);
    assert_eq!(r["submission"]["control_only"], true);
    assert_eq!(r["detail"]["identifiers_visible"], true);
    assert_eq!(r["detail"]["location_visible"], true);
    assert_eq!(r["detail"]["attribution_visible"], true);
    assert_eq!(r["inaccessible_target"]["identity_disclosed"], false);
}

#[test]
fn errors_and_uncertain_submission_preserve_inputs_and_do_not_duplicate_writes() {
    let r = support::run("guided-recoverable-save");
    for failure in [
        "required_field",
        "datatype",
        "network_after_acceptance",
        "conflict",
        "permission",
    ] {
        let observed = &r["failures"][failure];
        assert!(
            observed["authorized_inputs_before"]
                .as_object()
                .is_some_and(|o| !o.is_empty())
        );
        assert_eq!(
            observed["authorized_inputs_before"],
            observed["authorized_inputs_after"]
        );
        assert_eq!(observed["success_shown"], false);
        assert!(!observed["message"].as_str().unwrap().is_empty());
    }
    for state in ["queued", "recovering", "committing"] {
        assert_eq!(r["pending"][state]["success_shown"], false);
        assert_eq!(r["pending"][state]["save_enabled"], false);
    }
    let duplicate = &r["duplicate_submit"];
    assert_eq!(duplicate["native_creations"], 1);
    assert_eq!(duplicate["operation_ids"].as_array().unwrap().len(), 1);
    let keys = duplicate["request_keys"].as_array().unwrap();
    assert!(keys.len() >= 2);
    assert!(keys[0].as_str().is_some_and(|key| !key.is_empty()));
    assert!(keys.iter().all(|key| key == &keys[0]));
    assert_eq!(r["completed"]["success_shown"], true);
}

#[test]
fn form_navigation_is_accessible_and_empty_states_have_a_recovery_action() {
    let r = support::run("guided-accessibility-and-states");
    for check in [
        "keyboard_create",
        "keyboard_edit",
        "keyboard_link",
        "visible_focus",
        "error_summary_focus",
        "error_field_links",
        "label_association",
        "help_association",
        "long_label_wrapping",
        "unicode_values",
        "loading_announced",
        "empty_workspace_action",
        "no_available_type_action",
    ] {
        assert_eq!(r["checks"][check]["passed"], true, "{check}");
        assert!(
            !r["checks"][check]["observation"]
                .as_str()
                .unwrap()
                .is_empty()
        );
    }
    assert_eq!(r["zoom"]["scale"], "2");
    assert_eq!(r["zoom"]["clipped_controls"], 0);
    assert_eq!(r["zoom"]["horizontal_page_scroll"], false);
    assert_eq!(r["loading"]["save_enabled"], false);
    assert_eq!(r["empty"]["save_enabled"], false);
    assert_eq!(r["generated"]["editable"], false);
    assert_eq!(r["source_required"]["can_be_disabled"], false);
}
