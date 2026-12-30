//! T091 requirements, registered before indexed search implementation.
use openmis_contracts::{Wire, dto};
use serde_json::{Value, json};
use std::collections::BTreeSet;
#[path = "../support/files.rs"]
mod support;

fn search(value: Value) -> Result<dto::SearchRequest, openmis_contracts::problem::WireError> {
    dto::SearchRequest::from_json(&value.to_string())
}
fn predicate(operator: &str) -> Value {
    json!({"kind":"predicate","field":"property:SCORE","operator":operator})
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
fn wire_filter_operands_and_field_names_are_strict() {
    for op in [
        "eq",
        "ne",
        "lt",
        "lte",
        "gt",
        "gte",
        "contains",
        "starts_with",
    ] {
        let mut p = predicate(op);
        assert!(search(json!({"filter":p})).is_err(), "{op}");
        p["value"] = json!({"kind":"integer","value":"9007199254740993"});
        assert!(search(json!({"filter":p})).is_ok(), "{op}");
        p["values"] = json!([{"kind":"integer","value":"1"}]);
        assert!(search(json!({"filter":p})).is_err(), "{op}");
    }
    for op in ["is_set", "is_null"] {
        let mut p = predicate(op);
        assert!(search(json!({"filter":p})).is_ok());
        p["value"] = Value::Null;
        assert!(search(json!({"filter":p})).is_err());
    }
    for value in [
        json!({"kind":"predicate","field":"id; DROP TABLE samples","operator":"is_set"}),
        json!({"kind":"predicate","field":"code","operator":"execute","value":{"kind":"text","value":"x"}}),
        json!({"kind":"predicate","field":"code","operator":"in","values":[]}),
        json!({"kind":"predicate","field":"code","operator":"eq","values":[{"kind":"text","value":"x"}]}),
        json!({"kind":"all","filters":[]}),
        json!({"kind":"not","filter":predicate("is_set"),"unexpected":true}),
    ] {
        assert!(search(json!({"filter":value})).is_err(), "{value}");
    }
}

#[test]
fn wire_depth_and_node_budgets_apply_to_the_entire_expression() {
    let mut filter = predicate("is_set");
    for _ in 1..8 {
        filter = json!({"kind":"not","filter":filter});
    }
    assert!(search(json!({"filter":filter})).is_ok());
    assert!(search(json!({"filter":{"kind":"not","filter":filter}})).is_err());
    assert!(
        search(json!({"filter":{"kind":"all","filters":vec![predicate("is_set");63]}})).is_ok()
    );
    assert!(
        search(json!({"filter":{"kind":"all","filters":vec![predicate("is_set");64]}})).is_err()
    );
    let half = json!({"kind":"any","filters":vec![predicate("is_set");32]});
    assert!(search(json!({"filter":{"kind":"all","filters":[half,half]}})).is_err());
}

#[test]
fn wire_query_options_preserve_precision_and_bound_pages() {
    for limit in [1, 50, 200] {
        assert!(search(json!({"limit":limit})).is_ok());
    }
    for value in [
        json!({"limit":0}),
        json!({"limit":201}),
        json!({"kinds":[]}),
        json!({"kinds":["objects","objects"]}),
        json!({"sort":[{"field":"password","direction":"asc"}]}),
        json!({"sort":[{"field":"code","direction":"random"}]}),
    ] {
        assert!(search(value).is_err());
    }
    let value = json!({"filter":{"kind":"predicate","field":"property:SCORE","operator":"eq","value":{"kind":"integer","value":"9007199254740993"}}});
    let decoded = search(value.clone()).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&decoded.to_json().unwrap()).unwrap(),
        value
    );
    assert!(search(json!({})).is_ok());
}

#[test]
fn typed_predicates_preserve_absence_null_precision_and_native_array_semantics() {
    let r = run("search-predicates");
    // The scenario must call the actual domain predicate evaluator, including
    // explicit canonical null when a native installation cannot store that case.
    assert_eq!(r["predicate_origin"], "rust-domain");
    for (case, expected) in [
        ("absent_eq", false),
        ("absent_ne", false),
        ("absent_is_set", false),
        ("absent_is_null", false),
        ("not_absent_eq", true),
        ("null_is_set", false),
        ("null_is_null", true),
        ("empty_text_is_set", true),
        ("empty_text_is_null", false),
        ("json_null_is_null", false),
        ("large_integer_gt", true),
        ("precise_decimal_gt", true),
        ("unicode_contains", true),
        ("contains_case_sensitive", false),
        ("starts_with", true),
        ("date_order", true),
        ("timestamp_same_instant", true),
        ("ordered_array_reversed_eq", false),
        ("set_reversed_eq", true),
        ("array_null_member_eq", true),
        ("array_null_versus_empty_eq", false),
        ("all_expression", true),
        ("any_expression", true),
        ("in_expression", true),
        ("known_property_unassigned_type", false),
    ] {
        let observed = &r["predicates"][case];
        assert!(observed["input"].is_object(), "{case}");
        assert_eq!(observed["matched"], expected, "{case}");
    }
    for case in [
        "unknown_property",
        "wrong_scalar_kind",
        "in_mixed_kinds",
        "text_order",
        "numeric_contains",
        "array_order",
        "wrong_array_element_kind",
        "unknown_sort_field",
    ] {
        assert_eq!(r["invalid"][case]["status"], 422, "{case}");
        assert_eq!(r["invalid"][case]["query_executed"], false, "{case}");
    }
}

#[test]
fn cursor_paging_binds_query_principal_installation_sort_and_generation() {
    let r = run("search-cursors");
    let pages = r["pages"].as_array().unwrap();
    assert!(pages.len() >= 3);
    let mut ids = Vec::new();
    for page in pages {
        assert!(page["items"].as_array().unwrap().len() <= 2);
        assert_eq!(page["index_status"], "ready");
        for item in page["items"].as_array().unwrap() {
            ids.push(item["id"].as_str().unwrap().to_owned());
        }
    }
    assert_eq!(ids.len(), ids.iter().collect::<BTreeSet<_>>().len());
    assert_eq!(json!(ids), r["expected_ids_in_order"]);
    assert!(ids.len() >= 5);
    for change in [
        "query",
        "filter",
        "kinds",
        "sort",
        "limit",
        "principal",
        "installation",
        "malformed_token",
    ] {
        assert_eq!(r["changed_cursor"][change]["status"], 400, "{change}");
        assert_eq!(r["changed_cursor"][change]["items"], json!([]));
    }
    assert_eq!(r["changed_cursor"]["generation"]["status"], 409);
    assert_eq!(r["changed_cursor"]["generation"]["code"], "stale_cursor");
    assert_eq!(r["sort_tie_breaker"], "id");
    assert_eq!(r["listing_filter_ids"], r["search_filter_ids"]);
}

#[test]
fn projections_never_replace_canonical_access_or_claim_rebuild_completeness() {
    let r = run("search-authorization-readiness");
    assert!(r["seeded_hidden_count"].as_u64().unwrap() > 0);
    for phase in [
        "initial",
        "permission_revoked_after_indexing",
        "predicate_changed_after_indexing",
        "reference_target_revoked",
    ] {
        let observed = &r["reads"][phase];
        assert_eq!(observed["returned_ids"], observed["canonical_expected_ids"]);
        assert_eq!(observed["hidden_identity_disclosed"], false);
        assert_eq!(observed["unfiltered_count_disclosed"], false);
        assert_eq!(observed["canonical_access_rechecked"], true);
        assert_eq!(observed["canonical_predicate_rechecked"], true);
    }
    assert_ne!(
        r["before_handover_generation"],
        r["after_handover_generation"]
    );
    for phase in ["legacy_return", "rebuilding", "unavailable"] {
        assert_ne!(r["index"][phase]["status"], "ready");
        assert_eq!(r["index"][phase]["complete_results_claimed"], false);
    }
    assert_eq!(r["index"]["rebuilt"]["status"], "ready");
    assert_eq!(
        r["index"]["rebuilt"]["returned_ids"],
        r["index"]["rebuilt"]["canonical_expected_ids"]
    );
    assert_eq!(r["direct_identifier_during_rebuild"]["status"], 200);
    assert_eq!(r["pending_operation_indexed"], false);
    assert_eq!(r["completed_operation_indexed_once"], true);
}
