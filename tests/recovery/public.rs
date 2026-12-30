//! Public HTTP mutations on the isolated native copy; protocol-only runs cannot pass.
#[path = "../support/collaboration.rs"]
mod support;
use serde_json::json;
use support::{comparison, nonempty, unchanged};

fn run(case: &str) -> serde_json::Value {
    support::run(&format!("recovery-{case}"), None)
}

#[test]
fn record_crashes_resolve_the_retained_decision_once_after_physical_retirement() {
    for (point, committed) in [
        ("intent-durable", false),
        ("before-prepare", false),
        ("after-first-prepare", false),
        ("after-all-prepares", false),
        ("after-decision", true),
        ("after-first-resolution", true),
        ("after-all-resolutions", true),
        ("after-publication", true),
        ("response-lost", true),
    ] {
        let r = run(point);
        assert_eq!(r["admission_status"], 202);
        assert_eq!(r["fault"]["worker_terminated"], true);
        assert_eq!(r["fault"]["termination"], "process_exit_without_unwinding");
        assert_eq!(r["worker_returned_success"], false);
        assert_eq!(
            r["settled"]["state"],
            if committed { "completed" } else { "failed" }
        );
        assert_eq!(
            r["settled"]["decision"],
            if committed { "commit" } else { "abort" }
        );
        assert_eq!(r["recovery"]["business_resubmissions"], 0);
        assert_eq!(r["recovery"]["pending_operations"], json!([]));
        nonempty(&r["required_participants"]);
        assert_eq!(
            r["native_readback"]["native"],
            r["native_readback"]["expected"]
        );
        assert_eq!(
            r["native_history"]["new_closed_intervals"],
            u64::from(committed)
        );
        assert_eq!(
            r["recovery"]["replay"]["native_before"],
            r["recovery"]["replay"]["native_after"]
        );
        assert!(
            r["transitions"]
                .as_array()
                .unwrap()
                .iter()
                .any(|t| t["recovery_epoch"].as_u64().is_some())
        );
    }
}

#[test]
fn file_crashes_cover_each_prepare_database_resolution_and_storage_rename_boundary() {
    for point in [
        "after-staging-fsync",
        "before-prepare",
        "after-first-prepare",
        "after-all-prepares",
        "after-decision",
        "after-main-commit",
        "after-pathinfo-commit",
        "after-storage-before-image",
        "after-storage-after-image",
        "after-publication",
        "response-lost",
    ] {
        let r = run(&format!("file-{point}"));
        assert_eq!(r["fault"]["worker_terminated"], true);
        assert_eq!(r["recovery"]["former_owner_fenced"], true);
        assert_eq!(r["recovery"]["business_resubmissions"], 0);
        assert_eq!(r["recovery"]["unresolved_prepared"], json!([]));
        assert_eq!(r["recovery"]["unresolved_storage"], json!([]));
        assert_eq!(
            r["recovery"]["observed_files"],
            r["recovery"]["expected_files"]
        );
        assert_eq!(r["unrelated_files_preserved"], true);
    }
}

#[test]
fn response_loss_replica_replay_and_pruning_preserve_the_original_operation() {
    let r = run("idempotency-replicas-and-pruning");
    assert_eq!(r["lost_response"]["actual_response_discarded"], true);
    for phase in [
        "while_pending",
        "after_commit",
        "other_replica",
        "after_pruning",
    ] {
        assert_eq!(
            r["replays"][phase]["operation_id"],
            r["original_operation_id"]
        );
        assert_eq!(r["replays"][phase]["new_business_submissions"], 0);
    }
    assert_eq!(r["pruned_receipt"]["result_pruned"], true);
    assert!(r["pruned_receipt"].get("result").is_none());
    nonempty(&r["pruned_receipt"]["result_identity"]);
    assert_eq!(r["native_effect_count"], 1);
    assert_eq!(r["duplicate_history_entries"], 0);
    comparison(&r["native_readback"]);
    comparison(&r["attributed_history"]);
    assert_eq!(r["other_principal_receipt_status"], 404);
    assert_eq!(r["revoked_access_replay_status"], 404);
}

#[test]
fn a_live_expired_owner_cannot_be_replaced_without_a_verified_physical_fence() {
    let r = run("stale-live-owner");
    assert_eq!(r["live_owner"]["alive_after_lease_expiry"], true);
    nonempty(&r["live_owner"]["prepared_before_fence"]);
    for field in [
        "unfenced_reclaim_rejected",
        "unfenced_recovery_claim_rejected",
    ] {
        assert_eq!(r["live_owner"]["unfenced_recovery"][field], true);
    }
    assert_eq!(
        r["live_owner"]["job_before_unfenced_claim"],
        r["live_owner"]["job_after_unfenced_claim"]
    );
    assert_eq!(r["settled"]["state"], "completed");
    assert_eq!(r["recovery"]["business_resubmissions"], 0);
}

#[test]
fn a_failed_fence_preserves_the_original_decision_and_native_work_until_repaired() {
    for case in ["storage-fence-denied", "participant-inaccessible"] {
        let r = run(case);
        assert_eq!(r["failed_fence"]["ownership_transferred"], false);
        assert_eq!(
            r["failed_fence"]["retained_operation"]["decision"],
            "commit"
        );
        assert_ne!(
            r["failed_fence"]["retained_operation"]["state"],
            "completed"
        );
        unchanged(
            &json!({"before":r["failed_fence"]["native_before"], "after":r["failed_fence"]["native_after"]}),
        );
        assert_eq!(r["settled"]["state"], "completed");
    }
}

#[test]
fn partial_file_publication_keeps_an_open_stream_pinned_and_blocks_mixed_reads() {
    let r = run("partial-publication-readers");
    nonempty(&r["reads"]);
    assert_eq!(r["pinned_stream"]["sha256"], r["original_sha256"]);
    assert_eq!(r["pinned_stream"]["mixed_chunks"], false);
    assert_eq!(
        r["new_stream_after_recovery"]["sha256"],
        r["replacement_sha256"]
    );
    assert_eq!(r["snapshot_after_recovery"]["sha256"], r["original_sha256"]);
}
