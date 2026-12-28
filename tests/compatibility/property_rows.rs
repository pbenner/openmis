use openmis_compatibility::openbis_7_0::mutations::property_rows::{
    ExistingRow, RowChoice, RowMode, plan_rows,
};
use serde_json::Value;
use std::collections::BTreeSet;

fn observations() -> Value {
    serde_json::from_str(include_str!(
        "../../fixtures/openbis-7.0.0/mutation-observations.json"
    ))
    .unwrap()
}
fn rows<'a>(data: &'a Value, stage: &str, assignment: i64) -> Vec<&'a Value> {
    data["states"][stage]["sample"]["properties"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["stpt_id"] == assignment)
        .collect()
}
#[test]
fn native_row_reuse_matches_measured_scalar_array_vocabulary_and_reference_changes() {
    let data = observations();
    for (before, after) in [
        ("created", "updated"),
        ("updated", "unchanged_update"),
        ("unchanged_update", "changed_arrays"),
        ("changed_arrays", "equal_arrays"),
        ("equal_arrays", "reduced_multi"),
        ("reduced_multi", "expanded_multi"),
        ("expanded_multi", "unset"),
        ("unset", "restored_value"),
        ("restored_value", "other_actor"),
    ] {
        for assignment in [1, 3, 7, 10, 12, 13, 14, 15, 16, 17, 18] {
            let old = rows(&data, before, assignment);
            let new = rows(&data, after, assignment);
            let references = matches!(assignment, 10 | 17);
            let existing: Vec<_> = old
                .iter()
                .map(|r| ExistingRow {
                    key: r["id"].as_i64().unwrap(),
                    reference: r["samp_prop_id"].as_i64(),
                })
                .collect();
            let incoming: Vec<_> = new.iter().map(|r| r["samp_prop_id"].as_i64()).collect();
            let plan = plan_rows(
                if references {
                    RowMode::SampleReference
                } else {
                    RowMode::Positional
                },
                &existing,
                &incoming,
            )
            .unwrap();
            for (choice, actual) in plan.rows.iter().zip(&new) {
                let key = actual["id"].as_i64().unwrap();
                match choice {
                    RowChoice::Reuse(old_key) => {
                        assert_eq!(*old_key, key, "{before}->{after} assignment {assignment}")
                    }
                    RowChoice::Allocate => assert!(!existing.iter().any(|r| r.key == key)),
                }
            }
            let actual_removed: BTreeSet<_> = existing
                .iter()
                .map(|r| r.key)
                .filter(|key| !new.iter().any(|r| r["id"] == *key))
                .collect();
            assert_eq!(
                plan.removed.into_iter().collect::<BTreeSet<_>>(),
                actual_removed
            );
        }
    }
}
#[test]
fn reference_reordering_keeps_identity_and_bad_inventories_are_rejected() {
    let old = [
        ExistingRow {
            key: 11,
            reference: Some(101),
        },
        ExistingRow {
            key: 12,
            reference: Some(102),
        },
    ];
    let plan = plan_rows(RowMode::SampleReference, &old, &[Some(102), Some(101)]).unwrap();
    assert_eq!(plan.rows, vec![RowChoice::Reuse(12), RowChoice::Reuse(11)]);
    assert!(plan.removed.is_empty());
    assert!(plan_rows(RowMode::SampleReference, &old, &[Some(101), Some(101)]).is_err());
    assert!(plan_rows(RowMode::SampleReference, &old, &[None]).is_err());
    assert!(plan_rows(RowMode::SampleReference, &[old[0], old[0]], &[]).is_err());
    assert!(plan_rows(RowMode::Positional, &old, &[None]).is_err());
    assert!(plan_rows(RowMode::Positional, &[], &vec![None; 4097]).is_err());
}
