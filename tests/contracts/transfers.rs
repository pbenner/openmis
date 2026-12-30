//! T092: immutable manifests, bounded chunks and durable publication requirements.
use openmis_contracts::{Wire, dto};
use serde_json::{Value, json};
use std::collections::BTreeSet;
#[path = "../support/files.rs"]
mod support;

fn context() -> Value {
    json!({"process_id":"process","process_revision":"revision-1","node_id":"measure","binding_role":"output","binding":{"schema_release_id":"release-1","kind":"datasets","type_code":"RAW_DATA"}})
}
fn request(target: Value) -> Value {
    json!({"target":target,"files":[{"file_key":"empty","logical_path":"Größe/測定.txt","size_bytes":"0"}]})
}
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

#[test]
fn wire_process_context_belongs_only_to_dataset_registration() {
    let target = json!({"kind":"dataset_registration","owner":{"kind":"objects","id":"specimen"},"type_code":"RAW_DATA","properties":{},"process_context":context()});
    let value = request(target);
    let decoded = dto::CreateTransferRequest::from_json(&value.to_string()).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&decoded.to_json().unwrap()).unwrap(),
        value
    );
    for mut target in [
        json!({"kind":"entity_files","owner":{"kind":"objects","id":"specimen"},"parent_id":null}),
        json!({"kind":"entity_file_replacement","file_id":"file","expected_revision":"file:1"}),
    ] {
        assert!(
            dto::CreateTransferRequest::from_json(&request(target.clone()).to_string()).is_ok()
        );
        target["process_context"] = context();
        assert!(dto::CreateTransferRequest::from_json(&request(target).to_string()).is_err());
    }
}

#[test]
fn wire_sizes_and_finalize_checksums_are_lossless_and_required() {
    let mut value = request(
        json!({"kind":"entity_file_replacement","file_id":"file","expected_revision":"file:1"}),
    );
    value["files"][0]["size_bytes"] = json!("9007199254740993");
    let decoded = dto::CreateTransferRequest::from_json(&value.to_string()).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&decoded.to_json().unwrap()).unwrap(),
        value
    );
    for size in [json!(-1), json!(1), json!("-1"), json!("1.5")] {
        value["files"][0]["size_bytes"] = size;
        assert!(dto::CreateTransferRequest::from_json(&value.to_string()).is_err());
    }
    for value in [
        json!({"manifest_revision":"r","file_checksums":[]}),
        json!({"file_checksums":[{"file_key":"f","sha256":"a".repeat(64)}]}),
        json!({"manifest_revision":"r","file_checksums":[{"file_key":"f","sha256":"incorrect"}]}),
        json!({"manifest_revision":"r","file_checksums":[{"file_key":"f","sha256":"a".repeat(64)}],"process_context":context()}),
    ] {
        assert!(dto::FinalizeTransferRequest::from_json(&value.to_string()).is_err());
    }
}

#[test]
fn multifile_and_empty_files_have_a_fixed_nonoverlapping_global_chunk_map() {
    let r = run("transfer-manifests");
    let chunk_bytes = 8_388_608_u64;
    assert_eq!(r["transfer"]["chunk_bytes"], chunk_bytes);
    let files = r["transfer"]["files"].as_array().unwrap();
    assert!(files.len() >= 3);
    let mut indices = BTreeSet::new();
    let mut empty = 0;
    for file in files {
        let size = file["size_bytes"].as_str().unwrap().parse::<u64>().unwrap();
        let first = file["first_chunk_index"]
            .as_str()
            .unwrap()
            .parse::<u64>()
            .unwrap();
        let count = file["chunk_count"]
            .as_str()
            .unwrap()
            .parse::<u64>()
            .unwrap();
        assert_eq!(count, size.div_ceil(chunk_bytes));
        if size == 0 {
            empty += 1;
        }
        for index in first..first + count {
            assert!(indices.insert(index));
        }
    }
    assert!(empty > 0);
    assert_eq!(indices, (0..indices.len() as u64).collect());
    assert_eq!(r["replayed_transfer"], r["transfer"]);
    for change in [
        "target",
        "file_order",
        "file_key",
        "logical_path",
        "size",
        "process_context",
    ] {
        assert_eq!(r["same_key_changes"][change]["status"], 409, "{change}");
    }
    for invalid in [
        "traversal",
        "absolute_path",
        "duplicate_normalized_path",
        "duplicate_file_key",
        "unsupported_link",
        "too_many_files",
    ] {
        // Unknown link fields and arrays exceeding the wire bound are malformed
        // (400). Valid shapes with invalid manifest semantics receive 422.
        let expected = if matches!(invalid, "unsupported_link" | "too_many_files") {
            400
        } else {
            422
        };
        assert_eq!(r["invalid"][invalid]["status"], expected, "{invalid}");
        assert_eq!(r["invalid"][invalid]["staging_created"], false);
    }
}

#[test]
fn chunks_resume_with_verified_bytes_and_cannot_finalize_incomplete_content() {
    let r = run("transfer-chunks");
    assert_eq!(r["first_chunk"]["status"], 204);
    assert_eq!(r["identical_retry"]["status"], 204);
    assert_eq!(r["identical_retry"]["stored_copies"], 1);
    assert_eq!(r["conflicting_retry"]["status"], 409);
    assert_eq!(r["conflicting_retry"]["original_bytes_preserved"], true);
    for invalid in [
        "checksum",
        "short_nonfinal_chunk",
        "oversized_chunk",
        "wrong_index",
        "wrong_offset",
        "wrong_file",
        "wrong_total_length",
    ] {
        assert!(
            (400..500).contains(&r["invalid"][invalid]["status"].as_u64().unwrap()),
            "{invalid}"
        );
        assert_eq!(r["invalid"][invalid]["accepted_bytes"], 0);
    }
    assert_eq!(
        r["before_restart"]["accepted_ranges"],
        r["after_restart"]["accepted_ranges"]
    );
    assert!(
        !r["after_restart"]["accepted_ranges"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(r["resume"]["already_accepted_chunks_resent"], 0);
    for invalid in [
        "missing_chunk",
        "missing_file_checksum",
        "whole_file_checksum",
        "stale_manifest",
    ] {
        assert!((400..500).contains(&r["finalize_errors"][invalid]["status"].as_u64().unwrap()));
        assert_eq!(
            r["finalize_errors"][invalid]["published_resources"],
            json!([])
        );
    }
    assert_eq!(r["finalize"]["state"], "completed");
    assert_eq!(
        r["finalize_retry"]["operation_id"],
        r["finalize"]["operation_id"]
    );
    assert_eq!(r["native_publications"], 1);
    assert_eq!(r["downloaded_file_sha256"], r["source_file_sha256"]);
    assert!(!r["source_file_sha256"].as_object().unwrap().is_empty());
    assert_eq!(r["empty_file"]["size_bytes"], "0");
    assert_eq!(r["empty_file"]["chunk_count"], "0");
}

#[test]
fn ranges_and_transfer_ownership_preserve_content_and_availability() {
    let r = run("transfer-ranges-ownership");
    for range in r["ranges"].as_array().unwrap() {
        let start = range["start"].as_u64().unwrap();
        let bytes = range["bytes"].as_array().unwrap();
        assert!(!bytes.is_empty() && bytes.len() <= 1024);
        assert_eq!(range["status"], 206);
        // The fixture's source is defined independently as byte(position % 251).
        for (i, byte) in bytes.iter().enumerate() {
            assert_eq!(byte.as_u64().unwrap(), (start + i as u64) % 251);
        }
        assert_eq!(range["content_length"], bytes.len());
    }
    assert!(r["ranges"].as_array().unwrap().len() >= 4);
    assert_eq!(r["unsatisfiable_range"]["status"], 416);
    // If-Range mismatch ignores the range and returns the complete selected
    // representation; it does not apply If-Match's precondition semantics.
    assert_eq!(r["stale_content_revision"]["status"], 200);
    assert_eq!(r["stale_content_revision"]["range_ignored"], true);
    assert_eq!(r["stale_content_revision"]["sha256"], r["source_sha256"]);
    for action in [
        "status",
        "list_chunks",
        "put_chunk",
        "finalize",
        "cancel",
        "download",
    ] {
        assert!((400..500).contains(&r["other_principal"][action]["status"].as_u64().unwrap()));
        assert_eq!(r["other_principal"][action]["content_disclosed"], false);
    }
    assert_eq!(r["unavailable_content"]["reported_as_empty"], false);
}

#[test]
fn cancellation_expiry_and_decided_recovery_cannot_delete_committed_bytes() {
    let r = run("transfer-cancellation-expiry");
    for case in ["cancel_before_decision", "expire_before_decision"] {
        assert_eq!(r[case]["published_resources"], json!([]));
        assert_eq!(r[case]["staging_removed_after_fenced_recovery"], true);
        assert_eq!(r[case]["unrelated_bytes_unchanged"], true);
    }
    for case in ["cancel_after_decision", "expire_after_decision"] {
        assert_eq!(r[case]["operation_state"], "completed");
        assert_eq!(r[case]["commit_reversed"], false);
        assert_eq!(r[case]["committed_sha256"], r[case]["source_sha256"]);
        assert_eq!(r[case]["native_publications"], 1);
    }
    assert_eq!(r["stale_cleanup_owner"]["deleted_bytes"], 0);
    assert_eq!(r["cancel_retry"]["duplicate_effects"], 0);
}

#[test]
fn guided_registration_revalidates_immutable_context_and_only_publishes_on_commit() {
    let r = run("transfer-guided-registration");
    let pinned = &r["staged"]["target"]["process_context"];
    assert!(pinned.is_object());
    assert_eq!(r["staged"]["submission_count"], 0);
    assert_eq!(r["uploading"]["submission_count"], 0);
    assert_eq!(r["publishing"]["submission_count"], 0);
    assert_eq!(r["changed_context_same_key"]["status"], 409);
    assert_eq!(
        r["staged_after_rejected_change"]["target"]["process_context"],
        *pinned
    );
    for case in [
        "permission_revoked",
        "native_definition_changed",
        "process_workspace_restricted",
    ] {
        assert_ne!(r["revalidation"][case]["operation_state"], "completed");
        assert_eq!(r["revalidation"][case]["native_registrations"], 0);
        assert_eq!(r["revalidation"][case]["submission_count"], 0);
    }
    // Withdrawal does not invalidate an already-approved immutable release used
    // by this published process. New metadata changes still need source review.
    for case in ["completed", "source_withdrawn", "decided_recovery"] {
        assert_eq!(r[case]["operation_state"], "completed");
        assert_eq!(r[case]["process_context"], *pinned);
        assert_eq!(r[case]["submission_count"], 1);
        assert_eq!(r[case]["native_registrations"], 1);
        assert_eq!(r[case]["provenance_control_only"], true);
        assert_eq!(r[case]["provenance_published_with_receipt"], true);
    }
    assert_eq!(r["source_withdrawn"]["pinned_source_preserved"], true);
    assert_eq!(
        r["source_withdrawn"]["fresh_external_review_requested"],
        false
    );
}
