//! T118: shared workflow parity plus native-only packaging/session behavior.
#[path = "../support/desktop.rs"]
mod support;
use serde_json::json;

#[test]
fn catalog_composition_and_published_processes_keep_the_same_semantics() {
    let r = support::parity("catalog-processes");
    let o = &r["observations"];
    for check in [
        "supplied_catalog_visible",
        "source_authority_visible",
        "node_bindings_visible",
        "workflow_only_change_needs_no_source_approval",
        "withdrawn_release_keeps_published_process_usable",
        "pending_dependency_blocks_publication",
        "catalog_update_preserves_pins",
    ] {
        assert_eq!(o[check], true, "{check}");
    }
    assert_eq!(o["model_preparation_steps"], json!([]));
}

#[test]
fn all_source_review_paths_use_verified_evidence_without_local_approval() {
    let r = support::parity("schema-review");
    for case in [
        "G03", "G04", "G05", "G06", "G07", "G08", "G09", "G10", "G11", "G14",
    ] {
        assert_eq!(r["observations"][case]["passed"], true, "{case}");
        assert!(r["observations"][case]["public_readback"].is_object());
        assert!(
            !r["observations"][case]["actions"]
                .as_array()
                .unwrap()
                .is_empty()
        );
    }
    assert_eq!(r["observations"]["external_submission_sent"], false);
    assert_eq!(r["observations"]["local_approval_control"], false);
}

#[test]
fn record_navigation_editing_reconciliation_and_history_match_the_browser() {
    let r = support::parity("records-collaboration");
    for action in [
        "list",
        "search",
        "create",
        "edit",
        "link",
        "history",
        "reconcile",
        "delete",
        "restore",
    ] {
        assert_eq!(
            r["observations"][action]["public_readback_matches"], true,
            "{action}"
        );
        assert_eq!(
            r["observations"][action]["unauthorized_data_disclosed"],
            false
        );
    }
    assert_eq!(r["observations"]["lost_reply"]["duplicate_effects"], 0);
    assert_eq!(r["observations"]["pending"]["success_shown"], false);
}

#[test]
fn keyboard_zoom_and_unicode_remain_usable_in_the_packaged_webview() {
    let r = support::parity("keyboard-zoom");
    for check in [
        "keyboard_create",
        "keyboard_edit",
        "keyboard_reconcile",
        "visible_focus",
        "label_association",
        "error_summary_focus",
        "long_label_wrapping",
        "unicode_values",
        "unicode_glyphs",
    ] {
        assert_eq!(r["observations"][check]["passed"], true, "{check}");
    }
    assert_eq!(r["observations"]["zoom"]["scale"], "2");
    assert_eq!(r["observations"]["zoom"]["clipped_controls"], 0);
    assert_eq!(r["observations"]["zoom"]["horizontal_page_scroll"], false);
}

#[test]
fn expiration_revocation_and_incompatible_servers_disable_protected_views() {
    let r = support::parity("session-and-version");
    for case in ["expired", "revoked", "wrong_contract"] {
        let o = &r["observations"][case];
        assert_eq!(o["restricted_fields_visible"], false);
        assert_eq!(o["late_response_restored_state"], false);
        assert_eq!(o["mutation_sent_after_rejection"], false);
        assert_eq!(o["recovery_action_operable"], true);
    }
    assert_eq!(r["observations"]["web_storage_credentials"], json!([]));
}

#[test]
fn q04_installed_resources_work_without_the_checkout_from_read_only_and_unrelated_paths() {
    let r = support::run("packaged-relocation", "desktop");
    for case in [
        "without_checkout",
        "unrelated_cwd",
        "read_only_application",
        "spaces_and_unicode",
    ] {
        let o = &r["observations"][case];
        assert_eq!(o["login_visible"], true);
        assert_eq!(o["workspace_operable"], true);
        assert_eq!(o["application_directory_writes"], json!([]));
        assert_eq!(o["source_checkout_reads"], json!([]));
        assert_eq!(o["asset_failures"], json!([]));
    }
}

#[test]
fn native_dialog_transfers_are_bounded_resumable_and_truthful() {
    let r = support::run("native-transfers", "desktop");
    let o = &r["observations"];
    for check in [
        "approved_dialog_selection",
        "cancel_dialog_no_access",
        "opaque_handles_only",
        "range_download",
        "resume_same_manifest",
        "checksum_rejection",
        "cancel_before_commit",
        "too_late_cancel",
        "expiry_reselect",
        "waits_for_publication",
    ] {
        assert_eq!(o[check]["passed"], true, "{check}");
    }
    assert!(o["streamed_bytes"].as_u64().unwrap() >= 10 * 1024 * 1024 * 1024);
    assert!(o["largest_payload_buffer_bytes"].as_u64().unwrap() <= 8_388_608);
    assert_eq!(o["file_payload_bytes_across_ipc"], 0);
    assert_eq!(o["source_sha256"], o["download_sha256"]);
}

#[test]
fn access_administration_is_qualified_only_when_the_actual_workflow_exists() {
    let r = support::parity("access-administration");
    let o = &r["observations"];
    if o["implemented"] == true {
        for action in [
            "identity",
            "group",
            "membership",
            "role",
            "grant",
            "revocation",
        ] {
            assert_eq!(o[action]["public_readback_matches"], true);
            assert_eq!(o[action]["unauthorized_action_denied"], true);
        }
    } else {
        assert_eq!(o["implemented"], false);
        assert_eq!(o["release_qualification"], "deferred-to-US7");
        assert_eq!(o["administration_pass_claimed"], false);
        assert_eq!(o["unavailable_message_visible"], true);
    }
}
