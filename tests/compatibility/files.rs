//! T093 / C05: differential AFS/DSS behavior against the patched native reference.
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
fn comparison(value: &Value) {
    assert_eq!(value["native_origin"], "native-as-dss-afs");
    assert_eq!(value["openmis_origin"], "rust-adapter");
    assert!(value["native"].as_object().is_some_and(|v| !v.is_empty()));
    assert_eq!(value["native"], value["openmis"]);
}
fn preserved(r: &Value) {
    for key in [
        "unrelated_records",
        "unrelated_history",
        "unrelated_files",
        "native_storage_references",
    ] {
        assert!(r["before"][key].is_object());
        assert_eq!(r["before"][key], r["after"][key], "{key}");
    }
    assert_eq!(r["unresolved_participants"], json!([]));
}

#[test]
fn c05_immutable_dss_and_mutable_afs_have_distinct_native_identity_and_availability() {
    let r = run("files-native-distinction");
    for case in [
        "physical_dss",
        "afs_file",
        "afs_directory",
        "linked_dataset",
        "container_dataset",
        "missing_bytes",
        "archived_bytes",
    ] {
        comparison(&r["comparisons"][case]);
    }
    for action in ["replace", "move", "rename", "trash", "restore", "purge"] {
        assert!((400..500).contains(&r["immutable_dataset"][action]["status"].as_u64().unwrap()));
        assert_eq!(r["immutable_dataset"][action]["native_effects"], 0);
    }
    assert_eq!(
        r["immutable_dataset"]["before_sha256"],
        r["immutable_dataset"]["after_sha256"]
    );
    for case in [
        "linked_dataset",
        "container_dataset",
        "missing_bytes",
        "archived_bytes",
    ] {
        assert_eq!(r["availability"][case]["reported_as_empty"], false);
        assert_eq!(r["availability"][case]["download_success"], false);
    }
    preserved(&r);
}

#[test]
fn c05_afs_mutations_preserve_native_versions_attribution_and_bidirectional_history() {
    let r = run("files-native-lifecycle");
    for action in [
        "create_directory",
        "upload",
        "metadata",
        "rename",
        "move",
        "copy",
        "replace",
        "trash",
        "restore",
        "purge",
    ] {
        let observed = &r["actions"][action];
        assert_eq!(observed["operation_state"], "completed", "{action}");
        comparison(&observed["readback"]);
        assert_eq!(
            observed["native_history_delta"],
            observed["openmis_history_delta"]
        );
        // The native API creates the FILES ownership history once. Subsequent
        // file edits do not append database history or record a per-file actor.
        // Compare actual native deltas, including empty deltas and absent authors.
        assert!(observed["native_history_delta"].is_array());
        assert_eq!(observed["native_actor"], observed["openmis_native_actor"]);
        if let Some(actor) = observed["native_actor"].as_str() {
            assert!(!actor.is_empty());
            assert_eq!(observed["requested_actor"].as_str(), Some(actor));
        } else {
            assert!(observed["native_actor"].is_null());
            assert_eq!(observed["invented_native_attribution"], false);
        }
    }
    assert_ne!(
        r["replacement"]["old_version"],
        r["replacement"]["new_version"]
    );
    assert_eq!(r["replacement"]["old_id"], r["replacement"]["new_id"]);
    assert_ne!(r["copy"]["source_id"], r["copy"]["target_id"]);
    assert_eq!(r["copy"]["source_sha256"], r["copy"]["target_sha256"]);
    for phase in ["openmis_to_native", "native_edit_to_openmis"] {
        comparison(&r["roundtrip"][phase]);
        assert_eq!(r["roundtrip"][phase]["overlapping_writers"], false);
    }
    assert_eq!(r["history"]["preexisting_entries_preserved"], true);
    assert_eq!(r["history"]["duplicate_entries"], 0);
    preserved(&r);
}

#[test]
fn c05_snapshots_pin_native_versions_across_replacement_trash_and_handover() {
    let r = run("files-native-snapshots");
    let entries = r["snapshot"]["initial_entries"].as_array().unwrap();
    assert!(!entries.is_empty());
    for entry in entries {
        assert!(entry["file_id"].as_str().is_some_and(|v| !v.is_empty()));
        assert!(entry["version"].as_str().is_some_and(|v| !v.is_empty()));
        let hash = entry["sha256"].as_str().unwrap();
        assert!(hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()));
    }
    for phase in [
        "replaced",
        "renamed_and_moved",
        "trashed",
        "unsupported_version_purge_attempted",
        "native_return",
        "native_edit_return",
    ] {
        comparison(&r["snapshots"][phase]);
        assert_eq!(r["snapshots"][phase]["entries"], json!(entries));
        assert_eq!(r["snapshots"][phase]["all_pinned_bytes_equal"], true);
    }
    assert_eq!(r["snapshot"]["label_preserved"], true);
    assert_eq!(r["snapshot"]["native_attribution_preserved"], true);
    assert_eq!(r["snapshot_delete"]["operation_state"], "completed");
    assert_eq!(r["snapshot_delete"]["subsequent_read_status"], 404);
    assert_eq!(r["snapshot_delete"]["other_snapshot_bytes_preserved"], true);
    // Named groups are control metadata, not protection against native whole-file
    // purge. Retained manifests remain auditable when their bytes are unavailable.
    assert_eq!(r["whole_file_purge"]["operation_state"], "completed");
    assert!(
        r["whole_file_purge"]["pinned_download_status"]
            .as_u64()
            .unwrap()
            >= 400
    );
    assert_eq!(r["whole_file_purge"]["snapshot_manifest_preserved"], true);
    assert_eq!(r["whole_file_purge"]["current_bytes_substituted"], false);
    preserved(&r);
}

#[test]
fn c05_denied_file_operations_cannot_change_native_rows_history_or_bytes() {
    let r = run("files-native-denials");
    for case in [
        "observer_write",
        "revoked_access",
        "hidden_owner",
        "cross_owner_move",
        "stale_revision",
        "directory_cycle",
        "path_escape",
        "symlink_escape",
        "conflicting_name",
        "unsupported_version_purge",
    ] {
        let observed = &r["denied"][case];
        assert!(observed["status"].as_u64().unwrap() >= 400, "{case}");
        assert_eq!(observed["native_before"], observed["native_after"]);
        assert!(
            observed["native_before"]
                .as_object()
                .is_some_and(|v| !v.is_empty())
        );
        assert_eq!(observed["successful_history_entries"], 0);
        assert_eq!(observed["hidden_identity_disclosed"], false);
    }
    preserved(&r);
}
