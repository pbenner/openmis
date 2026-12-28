use super::support::{comparison, nonempty, run, unchanged};

#[test]
fn c01_inventory_and_reads_preserve_native_values_history_and_files() {
    let report = run("read-only-inventory", &["fixture", "verify-read-only"]);
    // C01 cannot supply its own qualification receipt before it has run. The
    // candidate must match; only the separately aggregated acceptance gate may
    // remain incomplete. This does not grant production write admission.
    assert_eq!(report["assessment"]["status"], "incomplete");
    assert!(
        report["assessment"]["issues"]
            .as_array()
            .unwrap()
            .iter()
            .all(|issue| issue["category"] == "acceptance-evidence")
    );
    assert_eq!(
        report["assessment"]["certified_capabilities"],
        serde_json::json!([])
    );
    assert!(report["assessment"]["source_commit"].is_null());
    for field in ["research_content", "sequences", "files", "history"] {
        unchanged(&report, field);
    }
    for name in [
        "spaces",
        "projects",
        "collections",
        "objects",
        "datasets",
        "placements",
        "properties",
        "definitions",
        "relations",
        "history",
        "file_content",
        "file_availability",
    ] {
        comparison(&report, name);
    }
    let cases = report["value_cases"].as_object().unwrap();
    for kind in [
        "text",
        "multiline_text",
        "integer",
        "real",
        "boolean",
        "date",
        "timestamp",
        "hyperlink",
        "xml",
        "json",
        "vocabulary",
        "object",
        "array",
        "null",
        "empty",
    ] {
        let case = &cases[kind];
        assert!(case.get("native").is_some());
        assert_eq!(case["native"], case["openmis"], "Value semantics: {kind}");
        if matches!(kind, "null" | "empty") {
            assert_ne!(cases["null"]["openmis"], cases["empty"]["openmis"]);
        }
    }
    for placement in ["shared", "space", "project", "collection", "component"] {
        let value = &report["placement_cases"][placement];
        nonempty(&value["native"]);
        assert_eq!(value["native"], value["openmis"]);
    }
}

#[test]
fn c04_native_authorization_includes_revocation_scope_and_internal_protection() {
    let report = run("authorization-matrix", &["fixture", "verify-read-only"]);
    for field in ["research_content", "files", "history"] {
        unchanged(&report, field);
    }
    for case in [
        "instance-admin",
        "space-observer",
        "outside-space",
        "project-enabled",
        "project-disabled",
        "group-revoked",
        "identity-disabled",
        "shared-record",
        "internal-type",
        "internal-type-read",
        "frozen-record",
        "denied-write",
    ] {
        let row = &report["authorization"][case];
        assert!(row["native_allowed"].is_boolean());
        assert_eq!(
            row["native_allowed"], row["openmis_allowed"],
            "Native authorization: {case}"
        );
        if matches!(
            case,
            "group-revoked"
                | "identity-disabled"
                | "outside-space"
                | "denied-write"
                | "internal-type"
                | "frozen-record"
        ) {
            assert_eq!(row["openmis_allowed"], false);
        }
        assert_eq!(row["successful_history_entries_added"], 0);
    }
    assert_eq!(
        report["authorization"]["space-observer"]["native_allowed"],
        true
    );
    assert_eq!(
        report["authorization"]["project-enabled"]["native_allowed"],
        true
    );
    assert_eq!(
        report["authorization"]["project-disabled"]["native_allowed"],
        false
    );
}

#[test]
fn c16_unsupported_profiles_are_preserved_and_explained_without_migration() {
    for mismatch in [
        "release-artifact",
        "runtime",
        "schema-version",
        "extra-native-object",
        "storage-identity",
        "known-source-contradiction",
        "unimplemented-behavior",
        "residual-materials",
    ] {
        let report = run(
            &format!("unsupported-{mismatch}"),
            &["fixture", "verify-read-only"],
        );
        assert_eq!(report["assessment"]["status"], "unsupported");
        let blockers = report["assessment"]["blockers"].as_array().unwrap();
        assert!(blockers.iter().any(|b| b["category"] == mismatch
            && b["remediation"].as_str().is_some_and(|s| !s.is_empty())));
        for field in ["research_content", "sequences", "files", "history"] {
            unchanged(&report, field);
        }
        assert_eq!(report["native_write_attempts"], 0);
        assert_eq!(report["admission"], "blocked");
    }
}
