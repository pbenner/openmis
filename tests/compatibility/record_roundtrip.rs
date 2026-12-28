use super::support::{comparison, nonempty, run, unchanged};

#[test]
fn nullable_arrays_match_before_and_after_native_updates_without_history_loss() {
    let report = run(
        "nullable-array-history",
        &["scenario", "roundtrip", "--fixture-only"],
    );
    for datatype in [
        "ARRAY_STRING",
        "ARRAY_INTEGER",
        "ARRAY_REAL",
        "ARRAY_TIMESTAMP",
    ] {
        let row = &report["arrays"][datatype];
        assert_eq!(row["patched_history_preserved"], true);
        assert_eq!(row["probe_record_removed"], true);
        assert!(
            row["historical_value"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v.is_null())
        );
        for phase in ["initial_differential", "updated_differential"] {
            let result = &row[phase];
            assert_eq!(result["datatype"], datatype);
            assert_eq!(result["adapter_revision"], report["adapter_revision"]);
            assert_eq!(result["native"], result["openmis"]);
            let properties: Vec<_> = result["openmis"]["history"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|v| v["kind"] == "property")
                .collect();
            assert_eq!(
                properties.len(),
                if phase == "initial_differential" {
                    1
                } else {
                    2
                }
            );
            assert!(properties.iter().any(|entry| {
                entry["value"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|v| v.is_null())
            }));
        }
        assert_eq!(
            row["initial_differential"]["record_id"],
            row["updated_differential"]["record_id"]
        );
    }
    assert_eq!(report["compatibility_certified"], false);
}

#[test]
fn c03_native_mutations_keep_identifiers_attribution_history_and_denied_state() {
    let report = run(
        "native-record-mutations",
        &["scenario", "roundtrip", "--fixture-only"],
    );
    for field in ["untouched_records", "files"] {
        unchanged(&report, field);
    }
    for kind in ["space", "project", "collection", "object", "dataset"] {
        let record = &report["created"][kind];
        let id = record["openmis_id"].as_str().unwrap();
        assert!(!id.is_empty());
        assert_eq!(record["native_id"], id);
        assert_eq!(record["native_occurrences"], 1);
        assert_eq!(record["native_actor"], record["requested_actor"]);
        assert!(!record["requested_actor"].as_str().unwrap().is_empty());
    }
    for action in ["create", "update", "link", "unlink", "delete", "restore"] {
        let change = &report["mutations"][action];
        assert_eq!(change["receipt_state"], "completed");
        nonempty(&change["native_history_delta"]);
        assert_eq!(
            change["native_history_delta"],
            change["openmis_history_delta"]
        );
        assert_eq!(change["native_result"], change["openmis_result"]);
        assert!(!change["native_result"].is_null());
        assert_eq!(change["unresolved_participants"], serde_json::json!([]));
    }
    for denied in [
        "observer-edit",
        "stale-revision",
        "internal-type",
        "frozen-record",
        "unique-value",
        "invalid-reference",
        "protected-delete",
    ] {
        let case = &report["denied"][denied];
        assert_eq!(case["accepted"], false);
        nonempty(&case["before"]);
        assert_eq!(case["before"], case["after"]);
        assert_eq!(case["successful_history_entries_added"], 0);
    }
    assert_eq!(
        report["generated_identifiers"]["source"],
        "native-allocation"
    );
    nonempty(&report["generated_identifiers"]["native_observations"]);
    comparison(&report, "relations");
}

#[test]
fn c02_repeated_bidirectional_cycle_observes_legacy_edits_and_preserves_untouched_data() {
    let report = run(
        "bidirectional-record-roundtrip",
        &["scenario", "roundtrip", "--fixture-only"],
    );
    for field in ["untouched_records", "files"] {
        unchanged(&report, field);
    }
    let cycles = report["cycles"].as_array().unwrap();
    assert!(cycles.len() >= 2);
    for cycle in cycles {
        assert_eq!(
            cycle["family_order"],
            serde_json::json!(["legacy", "openmis", "legacy", "openmis"])
        );
        nonempty(&cycle["legacy_edits"]);
        assert_eq!(cycle["legacy_edits"], cycle["openmis_observed_edits"]);
        assert_eq!(cycle["lost_acknowledged_mutations"], 0);
        assert_eq!(cycle["duplicate_effects"], 0);
        assert_eq!(cycle["unresolved_participants"], serde_json::json!([]));
        for name in [
            "identifiers",
            "values",
            "placements",
            "relations",
            "history",
            "permissions",
            "file_content",
        ] {
            comparison(cycle, name);
        }
    }
}
