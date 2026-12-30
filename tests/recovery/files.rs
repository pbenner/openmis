//! T093 / C05/C12: real storage crash injection and coherent public readers.
use serde_json::{Value, json};
#[path = "../support/files.rs"]
mod support;

fn run(case: &str) -> Value {
    support::run(
        case,
        &[
            "scenario",
            "files",
            "--size",
            "1MiB",
            "--include-afs-lifecycle",
        ],
    )
}
fn settled(r: &Value, committed: bool) {
    assert_eq!(r["fault"]["worker_terminated"], true);
    assert_eq!(r["recovery"]["former_owner_fenced"], true);
    assert_eq!(r["recovery"]["unresolved_prepared"], json!([]));
    assert_eq!(r["recovery"]["unresolved_storage"], json!([]));
    assert!(r["required_participants"].as_array().unwrap().len() >= 3);
    assert_eq!(
        r["recovery"]["resolved_participants"],
        r["required_participants"]
    );
    assert_eq!(r["recovery"]["business_resubmissions"], 0);
    assert_eq!(
        r["recovery"]["operation_state"],
        if committed { "completed" } else { "failed" }
    );
    assert_eq!(r["recovery"]["native_publications"], u64::from(committed));
    assert_eq!(
        r["recovery"]["native_history_delta"],
        r["recovery"]["expected_native_history_delta"]
    );
    assert_eq!(
        r["recovery"]["observed_files"],
        r["recovery"]["expected_files"]
    );
    assert!(
        r["recovery"]["observed_files"]
            .as_object()
            .is_some_and(|v| !v.is_empty())
    );
    assert_eq!(r["unrelated_files_preserved"], true);
    assert_eq!(r["native_readback"]["matches_committed_state"], true);
}

#[test]
fn c05_file_publication_before_decision_recovers_without_visible_partial_effects() {
    for point in [
        "before_prepare",
        "after_first_prepare",
        "after_all_prepares",
        "after_staging_fsync",
    ] {
        let r = run(&format!("files-crash-{point}"));
        assert!(r["at_fault"]["decision"].is_null());
        assert_eq!(r["at_fault"]["success_acknowledged"], false);
        assert_eq!(r["recovery"]["decision"], "abort");
        settled(&r, false);
    }
}

#[test]
fn c05_decided_file_publication_recovers_every_database_and_storage_participant_once() {
    for point in [
        "after_decision",
        "after_main_commit",
        "after_pathinfo_commit",
        "after_storage_before_image",
        "after_storage_after_image",
        "after_publication",
        "response_lost",
    ] {
        let r = run(&format!("files-crash-{point}"));
        assert_eq!(r["at_fault"]["decision"], "commit");
        assert_eq!(r["recovery"]["decision"], "commit");
        assert_eq!(r["replay"]["operation_id"], r["operation_id"]);
        assert_eq!(r["replay"]["duplicate_effects"], 0);
        settled(&r, true);
    }
}

#[test]
fn c12_public_reads_during_partial_file_publication_are_coherent_or_unavailable() {
    let r = run("files-partial-publication-readers");
    assert_eq!(r["at_fault"]["decision"], "commit");
    assert_eq!(r["at_fault"]["barrier"], "held");
    assert_eq!(r["at_fault"]["success_acknowledged"], false);
    for reader in [
        "entity",
        "search",
        "file_metadata",
        "file_listing",
        "download",
        "range_download",
        "snapshot_entries",
        "snapshot_download",
        "history",
    ] {
        let observed = &r["reads"][reader];
        if observed["status"] == 200 || observed["status"] == 206 {
            assert_eq!(observed["metadata_version"], "original");
            assert_eq!(observed["content_version"], "original");
        } else {
            assert_eq!(observed["status"], 503, "{reader}");
        }
        assert_eq!(observed["mixed_versions"], false);
        assert_eq!(observed["missing_bytes_reported_success"], false);
    }
    assert_eq!(r["pinned_stream"]["sha256"], r["original_sha256"]);
    assert_eq!(r["pinned_stream"]["mixed_chunks"], false);
    assert_eq!(
        r["new_stream_after_recovery"]["sha256"],
        r["replacement_sha256"]
    );
    assert_eq!(r["snapshot_after_recovery"]["sha256"], r["original_sha256"]);
    settled(&r, true);
}

#[test]
fn c05_failed_fencing_or_inaccessible_storage_never_grants_a_recovery_owner() {
    for case in ["files-failed-fence", "files-inaccessible-participant"] {
        let r = run(case);
        assert_eq!(r["ownership_transferred"], false);
        assert_eq!(r["success_acknowledged"], false);
        assert_eq!(r["new_owner_writes"], 0);
        assert_eq!(r["committed_content_deleted"], false);
        assert_eq!(r["affected_read_status"], 503);
        assert_eq!(r["retained_decision"], r["original_decision"]);
        assert_eq!(
            r["after_fault_removed"]["resolved_from_retained_journal"],
            true
        );
        assert_eq!(
            r["after_fault_removed"]["unresolved_participants"],
            json!([])
        );
    }
}
