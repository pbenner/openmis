//! T111: observable safe editing and native history in each graphical client.
use serde_json::{Value, json};
#[path = "../support/collaboration.rs"]
mod support;
use support::{comparison, nonempty, trash_comparison, unchanged};

fn run(case: &str) -> Value {
    let client = std::env::var("OPENMIS_GRAPHICAL_CLIENT").unwrap_or_else(|_| "browser".into());
    support::run(case, Some(&client))
}

#[test]
fn two_sessions_require_explicit_reconciliation_without_losing_authorized_inputs() {
    let r = run("ui-collaboration-reconciliation");
    assert_eq!(r["independent_sessions"], 2);
    assert_eq!(r["first_save"]["operation_state"], "completed");
    assert_eq!(r["stale_save"]["problem_status"], 412);
    assert_eq!(r["stale_save"]["success_shown"], false);
    assert_eq!(r["stale_save"]["retained_inputs"], r["entered_inputs"]);
    nonempty(&r["entered_inputs"]);
    assert_eq!(r["reload"]["explicit_user_action"], true);
    assert_eq!(r["reload"]["mutation_requests"], 0);
    assert_eq!(r["reconciliation"]["server_values_visible"], true);
    assert_eq!(r["reconciliation"]["retained_values_visible"], true);
    assert_eq!(r["reconciliation"]["explicit_choices_required"], true);
    assert_eq!(r["reconciliation"]["automatic_overwrite"], false);
    assert_eq!(
        r["reconciled_save"]["precondition"],
        r["reload"]["revision"]
    );
    assert_ne!(
        r["reconciled_save"]["idempotency_key"],
        r["stale_save"]["idempotency_key"]
    );
    assert_eq!(r["reconciled_save"]["operation_state"], "completed");
    assert_eq!(
        r["reconciled_save"]["first_session_changes_preserved"],
        true
    );
    assert_eq!(r["reconciled_save"]["user_choices_applied"], true);
    comparison(&r["native_readback"]);
}

#[test]
fn ambiguous_save_retains_inputs_and_retries_the_original_intent_without_false_success() {
    let r = run("ui-collaboration-retry");
    assert_eq!(r["interruption"]["actual_response_lost"], true);
    assert_eq!(r["interruption"]["success_shown"], false);
    assert_eq!(r["retained_inputs"], r["entered_inputs"]);
    nonempty(&r["entered_inputs"]);
    for field in ["idempotency_key", "precondition", "body"] {
        assert_eq!(r["retry"][field], r["original_request"][field]);
    }
    assert_eq!(
        r["operation_id_before_retry"],
        r["operation_id_after_retry"]
    );
    assert_eq!(r["native_effect_count"], 1);
    assert_eq!(r["duplicate_history_entries"], 0);
    assert_eq!(r["completion"]["operation_state"], "completed");
    assert_eq!(r["completion"]["success_shown"], true);
    comparison(&r["native_readback"]);
}

#[test]
fn native_history_is_authorized_paged_attributed_and_preserved_after_an_edit() {
    let r = run("ui-collaboration-history");
    assert_eq!(r["history"]["visible"], true);
    assert_eq!(r["history"]["paged"], true);
    assert_eq!(r["history"]["preexisting_entries_preserved"], true);
    assert_eq!(r["history"]["actor_time_values_visible"], true);
    assert_eq!(
        r["history"]["native_nulls_and_large_numbers_preserved"],
        true
    );
    assert_eq!(r["history"]["invented_entries"], 0);
    assert_eq!(r["history"]["duplicate_entries"], 0);
    assert_eq!(r["hidden_history"]["status"], 404);
    assert_eq!(r["hidden_history"]["entries_disclosed"], 0);
    comparison(&r["native_history"]);
}

#[test]
fn lifecycle_controls_explain_consequences_and_wait_for_actual_operation_outcomes() {
    let r = run("ui-collaboration-lifecycle");
    for action in ["delete", "restore"] {
        let observed = &r["actions"][action];
        assert_eq!(observed["consequences_visible"], true);
        assert_eq!(observed["explicit_user_confirmation"], true);
        assert_eq!(observed["pending_success_shown"], false);
        assert_eq!(observed["operation_state"], "completed");
        assert_eq!(observed["completed_success_shown"], true);
        assert_eq!(observed["state_matches_public_readback"], true);
        if action == "delete" {
            trash_comparison(&observed["native_readback"]);
            trash_comparison(&observed["native_history"]);
            comparison(&observed["native_trash"]);
            assert_eq!(observed["get_samples_omits_trashed_record"], true);
        } else {
            comparison(&observed["native_readback"]);
            comparison(&observed["native_history"]);
        }
    }
    assert_eq!(r["denied_action"]["success_shown"], false);
    assert_eq!(r["denied_action"]["message_visible"], true);
    unchanged(&r["denied_action"]["native_state"]);
    assert_eq!(r["history_preserved"], true);
}

#[test]
fn revoked_access_or_session_discards_restricted_editing_and_history_state() {
    let r = run("ui-collaboration-revocation");
    for kind in ["access_revoked", "session_revoked"] {
        let observed = &r[kind];
        assert_eq!(observed["save_succeeded"], false);
        assert_eq!(observed["success_shown"], false);
        assert_eq!(observed["restricted_fields_visible"], false);
        assert_eq!(observed["restricted_history_visible"], false);
        assert_eq!(observed["reconcile_action_available"], false);
        assert_eq!(observed["late_response_restored_restricted_state"], false);
        assert_eq!(observed["successful_history_entries_added"], 0);
        unchanged(&observed["native_state"]);
        assert_eq!(observed["browser_persistent_drafts"], json!([]));
    }
}
