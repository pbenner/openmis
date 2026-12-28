use super::support::{events, finished, immutable_decision, run};
use serde_json::json;

#[test]
fn c06_crash_after_intent_before_prepare_has_no_visible_effect() {
    let value = run("before-prepare", false);
    assert_eq!(value["fault"]["point"], "intent-durable");
    assert_eq!(value["fault"]["worker_terminated"], true);
    assert_eq!(value["at_fault"]["database_values"], json!([0, 0]));
    assert_eq!(value["at_fault"]["file_version"], "original");
    assert_eq!(value["at_fault"]["decision"], serde_json::Value::Null);
    assert_eq!(value["recovery"]["former_owner_fenced"], true);
    finished(&value, false);
}
#[test]
fn c07_crash_after_one_or_all_prepares_resolves_every_declared_participant() {
    for (case, count) in [("after-first-prepare", 1), ("after-all-prepares", 2)] {
        let value = run(case, false);
        assert_eq!(value["fault"]["worker_terminated"], true);
        assert_eq!(
            value["at_fault"]["prepared_transactions"]
                .as_array()
                .unwrap()
                .len(),
            count
        );
        assert_eq!(value["at_fault"]["database_values"], json!([0, 0]));
        assert_eq!(value["at_fault"]["decision"], serde_json::Value::Null);
        assert_eq!(value["at_fault"]["success_acknowledged"], false);
        assert_eq!(value["recovery"]["former_owner_fenced"], true);
        finished(&value, false);
    }
}
#[test]
fn c08_commit_survives_each_resolution_publication_and_response_loss_fault() {
    for case in [
        "after-decision",
        "after-first-resolution",
        "after-database-resolutions",
        "after-file-publication",
        "after-completion",
        "after-response-loss",
    ] {
        let value = run(case, false);
        assert_eq!(value["fault"]["worker_terminated"], true);
        assert_eq!(value["at_fault"]["decision"], "commit");
        assert_eq!(value["recovery"]["business_resubmissions"], 0);
        finished(&value, true);
        let id = value["operation_id"].as_str().unwrap();
        for replay in value["replays"].as_array().unwrap() {
            assert_eq!(replay["operation_id"], id);
            assert_eq!(replay["state"], "completed");
        }
        let events = events(&value);
        let decision = events
            .iter()
            .position(|event| event["kind"] == "decision-committed")
            .unwrap();
        let publication = events
            .iter()
            .position(|event| event["kind"] == "all-participants-resolved")
            .unwrap();
        let success = events
            .iter()
            .position(|event| event["kind"] == "success-acknowledged")
            .unwrap();
        assert!(decision < publication && publication < success);
    }
}
#[test]
fn c09_replay_precedes_stale_preconditions_and_survives_response_pruning() {
    let value = run("idempotency-replicas-and-pruning", false);
    finished(&value, true);
    let id = value["operation_id"].as_str().unwrap();
    let replays = value["replays"].as_array().unwrap();
    assert!(replays.len() >= 3);
    for replay in replays {
        assert_eq!(replay["operation_id"], id);
        assert_eq!(replay["allocated_ids"], value["allocated_ids"]);
    }
    assert_eq!(
        value["same_intent_stale_precondition"]["outcome"],
        "replayed"
    );
    assert_eq!(value["different_intent_same_key"]["status"], 409);
    assert_eq!(value["new_key_stale_precondition"]["status"], 409);
    assert_eq!(value["after_pruning"]["operation_id"], id);
    assert_eq!(value["after_pruning"]["result"], "pruned");
    assert_eq!(value["after_pruning"]["business_execution_count"], 1);
    assert_eq!(value["after_pruning"]["tombstone_present"], true);
    assert_eq!(value["other_principal_read"]["status"], 404);
    assert_eq!(value["revoked_access_replay"]["status"], 404);
}
#[test]
fn cancellation_cannot_reverse_a_commit_or_claim_success_early() {
    let before = run("cancel-before-decision", false);
    immutable_decision(&before, "abort");
    assert_eq!(before["cancellation"], "accepted");
    assert_eq!(before["after"]["state"], "cancelled");
    assert_eq!(before["after"]["database_values"], json!([0, 0]));
    assert_eq!(before["after"]["file_version"], "original");
    let after = run("cancel-after-decision", false);
    assert_eq!(after["cancellation"], "too-late");
    finished(&after, true);
}
#[test]
fn c12_all_supported_readers_observe_one_pinned_version_or_unavailability() {
    let value = run("partial-publication-readers", false);
    assert_eq!(value["at_fault"]["database_values"], json!([1, 0]));
    assert_eq!(value["at_fault"]["barrier"], "held");
    assert_eq!(value["at_fault"]["success_acknowledged"], false);
    let reads = value["reads_during_publication"].as_array().unwrap();
    for kind in ["record", "history", "relationship", "search", "download"] {
        let read = reads
            .iter()
            .find(|read| read["kind"] == kind)
            .expect("Every reader participates");
        assert!(read["status"] == 503 || read["outcome"] == "pinned-original");
        if read["outcome"] == "pinned-original" {
            assert_eq!(read["metadata_version"], "original");
            assert_eq!(read["file_version"], "original");
        }
    }
    assert_eq!(value["download"]["mixed_chunks"], false);
    assert_eq!(value["download"]["pinned_version_preserved"], true);
    finished(&value, true);
}
#[test]
fn c13_prepared_capacity_applies_backpressure_without_independent_commits() {
    let value = run("prepared-capacity", false);
    let limit = value["capacity"]["limit"].as_u64().unwrap();
    assert!(limit > 0);
    assert!(value["capacity"]["peak_prepared"].as_u64().unwrap() <= limit);
    assert_eq!(value["capacity"]["rejected_status"], 429);
    assert_eq!(value["capacity"]["rejected_operation_effects"], 0);
    assert_eq!(value["capacity"]["fallback_independent_commits"], 0);
    assert_eq!(value["after"]["unresolved_prepared"], json!([]));
}

#[test]
fn c08_crash_between_file_renames_preserves_commit_and_blocks_publication() {
    for (case, version) in [
        ("after-storage-before-image", "unpublished"),
        ("after-storage-after-image", "replacement"),
    ] {
        let value = run(case, false);
        assert_eq!(value["fault"]["worker_terminated"], true);
        assert_eq!(value["at_fault"]["database_values"], json!([1, 1]));
        assert_eq!(value["at_fault"]["file_version"], version);
        assert_eq!(value["at_fault"]["barrier"], "held");
        assert_eq!(value["at_fault"]["success_acknowledged"], false);
        finished(&value, true);
    }
}
