//! T110: public conditional mutations and actual native collaboration history.
use serde_json::json;
#[path = "../support/collaboration.rs"]
mod support;
use support::{comparison, nonempty, run, trash_comparison, unchanged};

#[test]
fn stale_edits_cannot_overwrite_a_newer_full_canonical_revision() {
    let r = run("collaboration-stale-edits", None);
    let sessions = r["sessions"].as_array().unwrap();
    assert_eq!(sessions.len(), 2);
    for session in sessions {
        nonempty(&session["actor_id"]);
        nonempty(&session["session_id"]);
        assert_eq!(session["opened_revision"], r["initial_revision"]);
    }
    assert_ne!(sessions[0]["actor_id"], sessions[1]["actor_id"]);
    assert_ne!(sessions[0]["session_id"], sessions[1]["session_id"]);
    assert_eq!(r["missing_precondition"]["status"], 428);
    assert_eq!(r["winner"]["operation_state"], "completed");
    assert_eq!(r["loser"]["admission_status"], 202);
    assert_eq!(r["loser"]["operation_state"], "failed");
    assert_eq!(r["loser"]["problem_status"], 412);
    assert_eq!(r["after_rejection"], r["winner"]["record"]);
    unchanged(&r["loser"]["native_state"]);
    assert_eq!(r["loser"]["successful_history_entries_added"], 0);
    // These controlled native changes retain the superficial scalar stamp, so
    // comparing only modification time/version cannot satisfy the requirement.
    for dimension in ["properties", "placement", "relationships", "lifecycle"] {
        let case = &r["canonical_revision_cases"][dimension];
        assert_eq!(case["scalar_stamp_before"], case["scalar_stamp_after"]);
        nonempty(&case["canonical_revision_before"]);
        nonempty(&case["canonical_revision_after"]);
        assert_ne!(
            case["canonical_revision_before"],
            case["canonical_revision_after"]
        );
        assert_eq!(case["operation_state"], "failed");
        assert_eq!(case["problem_status"], 412);
        unchanged(&case["native_state"]);
        assert_eq!(case["successful_history_entries_added"], 0);
    }
    comparison(&r["native_readback"]);
    comparison(&r["attributed_history"]);
}

#[test]
fn a_lost_response_replays_the_same_operation_before_rechecking_old_preconditions() {
    let r = run("collaboration-lost-response", None);
    assert_eq!(r["lost_response"]["actual_response_discarded"], true);
    nonempty(&r["original_operation_id"]);
    for phase in ["while_pending", "after_commit", "other_replica"] {
        let replay = &r["replays"][phase];
        assert_eq!(replay["operation_id"], r["original_operation_id"]);
        assert_eq!(replay["idempotency_key"], r["idempotency_key"]);
        assert_eq!(replay["precondition"], r["original_precondition"]);
        assert_eq!(replay["new_business_submissions"], 0);
    }
    assert_eq!(r["operation_state"], "completed");
    assert_ne!(r["current_revision"], r["original_precondition"]);
    assert_eq!(r["changed_intent_same_key"]["status"], 409);
    assert_eq!(r["native_effect_count"], 1);
    assert_eq!(r["duplicate_history_entries"], 0);
    assert_eq!(r["native_actor_id"], r["requested_actor_id"]);
    nonempty(&r["native_actor_id"]);
    comparison(&r["native_readback"]);
    comparison(&r["attributed_history"]);
}

#[test]
fn permission_revocation_after_admission_is_rechecked_under_the_native_locks() {
    let r = run("collaboration-lock-revocation", None);
    assert_eq!(r["admission"]["status"], 202);
    assert_eq!(r["admission"]["authorized"], true);
    assert_eq!(r["execution"]["authorized"], false);
    assert_eq!(r["revocation_before_locked_validation"], true);
    assert_eq!(r["operation_state"], "failed");
    assert!(matches!(r["problem_status"].as_u64(), Some(403 | 404)));
    unchanged(&r["native_state"]);
    assert_eq!(r["successful_history_entries_added"], 0);
    assert_eq!(r["revoked_read"]["status"], 404);
    assert_eq!(r["revoked_read"]["restricted_data_disclosed"], false);
    assert_eq!(
        r["revoked_operation_read"]["restricted_data_disclosed"],
        false
    );
    assert_eq!(r["fixture_grants_restored"], true);
    comparison(&r["attributed_history"]);
}

#[test]
fn deletion_and_restoration_preserve_native_relationships_history_and_later_legacy_edits() {
    let r = run("collaboration-lifecycle", None);
    for (action, state) in [("delete", "trashed"), ("restore", "active")] {
        let observed = &r["actions"][action];
        assert_eq!(observed["operation_state"], "completed");
        assert_eq!(observed["lifecycle"], state);
        for field in ["record", "relationships", "history"] {
            if action == "delete" {
                // Java getSamples omits trash. Retain the full independent SQL
                // comparison and additionally verify Java's trash membership.
                trash_comparison(&observed[field]);
            } else {
                comparison(&observed[field]);
            }
        }
        if action == "delete" {
            comparison(&observed["trash_api"]);
            assert_eq!(observed["get_samples_omits_trashed_record"], true);
        }
        assert_eq!(observed["preexisting_history_preserved"], true);
        assert_eq!(observed["native_attribution_preserved"], true);
        assert_eq!(observed["invented_native_history"], false);
    }
    for denied in ["observer_delete", "protected_delete", "stale_restore"] {
        let observed = &r["denied"][denied];
        assert_ne!(observed["operation_state"], "completed");
        unchanged(&observed["native_state"]);
        assert_eq!(observed["successful_history_entries_added"], 0);
    }
    assert_eq!(
        r["roundtrip"]["family_order"],
        // Read the subsequent Java edit only after retiring Java and reopening
        // the public Rust service; publication remains closed in legacy mode.
        json!([
            "openmis", "legacy", "openmis", "legacy", "openmis", "legacy"
        ])
    );
    assert_eq!(r["roundtrip"]["overlapping_writers"], false);
    comparison(&r["roundtrip"]["legacy_edit"]);
    comparison(&r["roundtrip"]["history"]);
}
