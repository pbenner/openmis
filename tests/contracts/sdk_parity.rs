//! T126: installed-package and four-surface evidence, supplied by the T139 runner.
#[path = "../support/automation.rs"]
mod support;

#[test]
fn installed_clients_have_catalog_wide_success_and_declared_negative_coverage() {
    let report = support::run("sdk-operation-conformance");
    let api: serde_json::Value = serde_json::from_str(include_str!(
        "../../specs/001-openmis-foundation/contracts/openapi.json"
    ))
    .unwrap();
    for surface in ["rust-async", "rust-blocking", "python-sync", "python-async"] {
        let results = report["clients"][surface]["operations"]
            .as_object()
            .unwrap();
        assert_eq!(results.len(), 96);
        for path in api["paths"].as_object().unwrap().values() {
            for operation in path.as_object().unwrap().values() {
                if let Some(name) = operation["operationId"].as_str() {
                    let result = &results[name];
                    assert_eq!(result["success"]["passed"], true, "{surface}/{name}");
                    for case in result["negative_responses"].as_array().unwrap() {
                        assert_eq!(case["passed"], true);
                        assert_eq!(case["typed_problem_preserved"], true);
                    }
                    assert_eq!(
                        result["uncovered_declared_responses"],
                        serde_json::json!([])
                    );
                }
            }
        }
    }
}

#[test]
fn installed_clients_are_relocatable_and_preserve_timeout_and_replay_semantics() {
    let report = support::run("sdk-client-boundaries");
    for surface in ["rust-async", "rust-blocking", "python-sync", "python-async"] {
        let result = &report["clients"][surface];
        for check in [
            "installed_without_checkout",
            "unrelated_working_directory",
            "spaces_and_unicode",
            "read_only_package",
            "two_client_endpoint_isolation",
            "timeout_does_not_cancel",
            "retry_keeps_intent_and_key",
            "pruned_result_does_not_resubmit",
            "unknown_required_variant_rejected",
            "precise_values",
            "null_absence_empty",
            "query_bound_pagination",
            "streamed_ranges",
        ] {
            assert_eq!(result[check]["passed"], true, "{surface}/{check}");
        }
        assert_eq!(
            result["undocumented_environment_reads"],
            serde_json::json!([])
        );
    }
}
