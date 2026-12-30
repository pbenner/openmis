//! T094: the same observable search/file workflows for browser and desktop.
use serde_json::{Value, json};
use std::collections::BTreeSet;
#[path = "../support/files.rs"]
mod support;

fn run(case: &str) -> Value {
    let client = std::env::var("OPENMIS_GRAPHICAL_CLIENT").unwrap_or_else(|_| "browser".into());
    assert!(matches!(client.as_str(), "browser" | "desktop"));
    let r = support::run(
        case,
        &["test-ui", "--client", &client, "--suite", "search-files"],
    );
    assert_eq!(r["client"]["kind"], client);
    assert_eq!(r["client"]["implementation"], "shared-wasm-ui");
    assert!(!r["client"]["version"].as_str().unwrap().is_empty());
    assert!(!r["client"]["actions"].as_array().unwrap().is_empty());
    assert_eq!(r["client"]["page_errors"], json!([]));
    assert_eq!(r["client"]["unexpected_external_requests"], json!([]));
    assert_eq!(r["client"]["fabricated_api_replies"], false);
    r
}

#[test]
fn typed_search_distinguishes_similar_authorized_records_and_preserves_return_context() {
    let r = run("ui-search-navigation");
    assert!(r["similar_name_records"].as_array().unwrap().len() >= 2);
    for action in [
        "typed_filter",
        "next_page",
        "select_record",
        "follow_relationship",
        "return_to_results",
    ] {
        assert_eq!(r["actions"][action]["completed"], true, "{action}");
    }
    let ids = r["paged_ids"].as_array().unwrap();
    assert!(ids.len() > 2);
    let unique = ids
        .iter()
        .map(|id| id.as_str().unwrap())
        .collect::<BTreeSet<_>>();
    assert_eq!(ids.len(), unique.len());
    assert_eq!(r["selected_record"]["id"], r["expected_record"]["id"]);
    assert!(
        r["selected_record"]["id"]
            .as_str()
            .is_some_and(|id| !id.is_empty())
    );
    for key in ["filter", "sort", "cursor", "selected_id"] {
        assert_eq!(r["before_navigation"][key], r["after_return"][key], "{key}");
    }
    assert_eq!(r["hidden_record_identity_visible"], false);
    assert_eq!(r["unfiltered_count_visible"], false);
}

#[test]
fn indexing_empty_and_unavailable_states_explain_how_to_continue() {
    let r = run("ui-search-states");
    for state in [
        "loading",
        "rebuilding",
        "unavailable",
        "empty",
        "stale_cursor",
    ] {
        assert!(
            r["states"][state]["message"]
                .as_str()
                .is_some_and(|v| !v.is_empty())
        );
        assert_eq!(r["states"][state]["announced"], true);
        assert_eq!(
            r["states"][state]["complete_results_claimed"],
            state == "empty"
        );
    }
    for state in ["rebuilding", "unavailable", "empty", "stale_cursor"] {
        assert_eq!(r["states"][state]["recovery_action_operable"], true);
    }
    assert_eq!(r["states"]["stale_cursor"]["user_filter_retained"], true);
    assert_eq!(r["states"]["empty"]["index_status"], "ready");
    assert_eq!(
        r["direct_identifier_during_rebuild"]["expected_record_opened"],
        true
    );
}

#[test]
fn file_panels_distinguish_immutable_mutable_and_unavailable_content() {
    let r = run("ui-file-panels");
    for panel in [
        "immutable_dataset",
        "mutable_file",
        "directory",
        "history",
        "trash",
        "snapshot",
    ] {
        assert_eq!(r["panels"][panel]["visible"], true);
        assert_eq!(r["panels"][panel]["matches_public_native_readback"], true);
    }
    assert_eq!(r["immutable_dataset"]["replace_action_available"], false);
    assert_eq!(r["mutable_file"]["replace_action_available"], true);
    for state in ["archived", "missing", "external", "container"] {
        assert_eq!(r["availability"][state]["reported_as_empty"], false);
        assert_eq!(r["availability"][state]["success_shown"], false);
        assert!(
            r["availability"][state]["message"]
                .as_str()
                .is_some_and(|v| !v.is_empty())
        );
    }
    for action in [
        "rename",
        "move",
        "copy",
        "trash",
        "restore",
        "create_snapshot",
        "open_snapshot",
        "delete_snapshot",
    ] {
        assert_eq!(
            r["actions"][action]["operation_state"], "completed",
            "{action}"
        );
        assert_eq!(r["actions"][action]["readback_matches"], true);
    }
    assert_eq!(r["snapshot_download"]["sha256"], r["original_file_sha256"]);
    assert_ne!(r["replacement_file_sha256"], r["original_file_sha256"]);
}

#[test]
fn selected_files_upload_in_bounded_slices_and_success_waits_for_publication() {
    let r = run("ui-file-selection-progress");
    assert!(r["selection"]["files"].as_array().unwrap().len() >= 3);
    assert_eq!(r["selection"]["includes_empty_file"], true);
    assert_eq!(r["selection"]["unicode_paths_preserved"], true);
    assert_eq!(r["selection"]["whole_file_buffered"], false);
    assert!(r["upload"]["largest_slice_bytes"].as_u64().unwrap() <= 8_388_608);
    let progress = r["upload"]["acknowledged_bytes"].as_array().unwrap();
    assert!(progress.len() >= 2);
    assert!(
        progress
            .windows(2)
            .all(|p| p[0].as_u64().unwrap() <= p[1].as_u64().unwrap())
    );
    assert_eq!(progress.last().unwrap(), &r["upload"]["source_bytes"]);
    for state in ["uploading", "staged", "publishing", "recovering"] {
        assert_eq!(r["states"][state]["success_shown"], false, "{state}");
    }
    assert_eq!(r["states"]["completed"]["success_shown"], true);
    assert!(
        !r["states"]["completed"]["resource_links"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(r["downloaded_files"], r["selected_file_digests"]);
    assert_eq!(r["native_publications"], 1);
}

#[test]
fn interrupted_uploads_resume_and_cancel_without_duplicate_or_false_outcomes() {
    let r = run("ui-transfer-interruption");
    assert_eq!(r["after_interruption"]["success_shown"], false);
    assert_eq!(r["after_interruption"]["selected_inputs_retained"], true);
    assert_eq!(
        r["resume"]["transfer_id"],
        r["before_interruption"]["transfer_id"]
    );
    assert_eq!(
        r["resume"]["request_key"],
        r["before_interruption"]["request_key"]
    );
    assert_eq!(r["resume"]["uses_reported_missing_ranges"], true);
    assert_eq!(r["resume"]["native_publications"], 1);
    assert_eq!(r["resume"]["download_sha256"], r["source_sha256"]);
    assert_eq!(
        r["cancel_before_decision"]["published_resources"],
        json!([])
    );
    assert_eq!(r["cancel_before_decision"]["cancelled_shown"], true);
    assert_eq!(r["cancel_after_decision"]["cancelled_shown"], false);
    assert_eq!(r["cancel_after_decision"]["completed_shown"], true);
    assert_eq!(r["revoked_access"]["hidden_content_disclosed"], false);
    assert_eq!(r["revoked_access"]["success_shown"], false);
    assert_eq!(r["expired_transfer"]["restart_action_operable"], true);
}

#[test]
fn search_and_file_workflows_support_keyboard_focus_labels_and_zoom() {
    let r = run("ui-search-files-accessibility");
    for action in [
        "set_filter",
        "page_results",
        "open_record",
        "follow_relationship",
        "select_files",
        "upload",
        "download",
        "resume",
        "cancel",
        "open_snapshot",
    ] {
        assert_eq!(r["keyboard"][action]["completed"], true, "{action}");
        assert_eq!(r["keyboard"][action]["mouse_events"], 0, "{action}");
    }
    assert_eq!(r["labels"]["unlabelled_controls"], 0);
    assert_eq!(r["focus"]["visible"], true);
    assert_eq!(r["focus"]["error_summary_focused"], true);
    assert_eq!(r["focus"]["error_link_targets_control"], true);
    assert_eq!(r["zoom"]["scale"], "2");
    assert_eq!(r["zoom"]["clipped_controls"], 0);
    assert_eq!(r["zoom"]["horizontal_page_scroll"], false);
    assert_eq!(r["long_unicode_paths"]["readable"], true);
    assert_eq!(r["progress"]["announced"], true);
}
