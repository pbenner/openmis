use super::support::{nonempty, run, unchanged};
use serde_json::Value;

fn exclusive(report: &Value) {
    let events = report["transitions"].as_array().unwrap();
    assert!(!events.is_empty());
    let mut sequence = 0;
    for event in events {
        let next = event["sequence"].as_u64().unwrap();
        assert!(next > sequence);
        sequence = next;
        assert!(event["writable_families"].as_array().unwrap().len() <= 1);
        if event["state"] == "enabled" {
            for proof in [
                "sql_fence",
                "filesystem_fence",
                "queues_settled",
                "journals_settled",
                "prepared_settled",
            ] {
                assert_eq!(event[proof], "verified");
            }
            assert!(
                event["fenced_generation"].as_u64().unwrap()
                    < event["incoming_generation"].as_u64().unwrap()
            );
        }
    }
}

#[test]
fn c15_outgoing_restart_residual_sessions_and_external_mutators_cannot_write() {
    for to in ["openmis", "legacy"] {
        let report = run(
            "handover-writer-exclusion",
            &["handover", "--to", to, "--fixture-only"],
        );
        exclusive(&report);
        assert_eq!(report["owner_after"], to);
        for field in ["research_content", "files", "history"] {
            unchanged(&report, field);
        }
        nonempty(&report["retired_processes"]);
        nonempty(&report["residual_sessions_before"]);
        assert_eq!(report["residual_sessions_after"], serde_json::json!([]));
        for probe in [
            "existing-sql-session",
            "fresh-sql-login",
            "outgoing-restart",
            "scheduled-job",
            "dropbox",
            "external-ingestor",
            "held-file-descriptor",
            "fresh-filesystem-open",
        ] {
            let result = &report["probes"][probe];
            assert_eq!(result["attempted"], true);
            assert_eq!(
                result["write_succeeded"], false,
                "Outgoing writer survived: {to}/{probe}"
            );
            assert!(result["evidence"].as_str().is_some_and(|s| !s.is_empty()));
        }
        if to == "openmis" {
            assert_eq!(report["derived_search"], "invalidated");
        }
    }
}

#[test]
fn c14_interruption_and_reversal_require_fresh_complete_fences() {
    for to in ["openmis", "legacy"] {
        for phase in [
            "admission-stopped",
            "database-fenced",
            "storage-fenced",
            "before-enable",
        ] {
            let report = run(
                &format!("handover-interrupted-{phase}"),
                &["handover", "--to", to, "--fixture-only"],
            );
            exclusive(&report);
            assert_eq!(report["at_interruption"]["admission"], "blocked");
            assert_eq!(report["at_interruption"]["incoming_write_succeeded"], false);
            assert_eq!(report["reversal"]["reused_old_proof"], false);
            assert_eq!(report["reversal"]["sql_fence"], "verified");
            assert_eq!(report["reversal"]["filesystem_fence"], "verified");
            assert_eq!(
                report["owner_after"],
                if to == "openmis" { "legacy" } else { "openmis" }
            );
            for field in ["research_content", "files", "history"] {
                unchanged(&report, field);
            }
        }
    }
}

#[test]
fn c14_unsettled_participants_and_incomplete_exclusion_block_handover() {
    for blocker in [
        "prepared-transaction",
        "filesystem-journal",
        "message-queue",
        "file-transfer",
        "unknown-mutator",
        "sql-fence-failed",
        "filesystem-fence-failed",
    ] {
        let report = run(
            &format!("handover-blocked-{blocker}"),
            &["handover", "--to", "openmis", "--fixture-only"],
        );
        exclusive(&report);
        assert_eq!(report["admission"], "blocked");
        assert_eq!(report["ownership_transferred"], false);
        assert_eq!(report["incoming_write_succeeded"], false);
        assert_eq!(report["blocker"], blocker);
        for field in [
            "research_content",
            "files",
            "history",
            "unresolved_participants",
        ] {
            unchanged(&report, field);
        }
    }
}
