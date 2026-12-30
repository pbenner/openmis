use openmis_domain::metadata::preview::*;
use serde_json::json;
fn definition(required: bool) -> TargetDefinition {
    TargetDefinition {
        key: DefinitionKey {
            kind: DefinitionKind::Assignment,
            code: "QUALITY_SCORE".into(),
            owner: Some("object:QUALITY_SPECIMEN".into()),
        },
        native: json!({"label":"Quality score","required":required}),
        constraints: Constraints {
            required,
            ..Constraints::default()
        },
    }
}
fn observation(current: Option<TargetDefinition>) -> Observation {
    Observation {
        key: definition(false).key,
        current,
        records: 3,
        values_present: 3,
        missing_required: 0,
        invalid_values: 0,
        dependent_references: 0,
        validation_complete: true,
        blockers: vec![],
    }
}
#[test]
fn compatible_edits_report_counts_and_unchanged_reapplication_has_no_effects() {
    let old = definition(false);
    let mut next = old.clone();
    next.native["label"] = json!("Measured quality");
    let state = NativeState {
        revision: "native-1".into(),
        observations: vec![observation(Some(old.clone()))],
    };
    let preview = assess("native-1", &[next], &[], &state).unwrap();
    assert!(preview.can_apply());
    assert!(!preview.no_op());
    assert_eq!(preview.changes[0].affected_records, 3);
    let no_op = assess("native-1", &[old], &[], &state).unwrap();
    assert!(no_op.can_apply());
    assert!(no_op.no_op());
}
#[test]
fn newly_required_fields_and_incompatible_value_constraints_preserve_existing_records() {
    let old = definition(false);
    let next = definition(true);
    let mut source = observation(Some(old));
    source.missing_required = 2;
    source.values_present = 1;
    let state = NativeState {
        revision: "native-1".into(),
        observations: vec![source],
    };
    let result = assess("native-1", &[next], &[], &state).unwrap();
    assert!(!result.can_apply());
    assert!(
        result
            .blockers
            .iter()
            .any(|b| b.code == BlockerCode::MissingRequiredValues)
    );
    for constraint in ["datatype", "multiplicity", "reference", "vocabulary"] {
        let old = definition(false);
        let mut next = old.clone();
        match constraint {
            "datatype" => next.constraints.datatype = Some("INTEGER".into()),
            "multiplicity" => next.constraints.multiple = Some(true),
            "reference" => next.constraints.reference_target = Some("TYPE_A".into()),
            "vocabulary" => next.constraints.vocabulary = Some("STAGES".into()),
            _ => unreachable!(),
        }
        let state = NativeState {
            revision: "native-1".into(),
            observations: vec![observation(Some(old))],
        };
        assert!(
            !assess("native-1", &[next], &[], &state)
                .unwrap()
                .can_apply(),
            "{constraint}"
        );
    }
}
#[test]
fn removals_are_scoped_and_references_invalid_values_and_unknown_semantics_block() {
    let old = definition(false);
    let key = old.key.clone();
    let mut source = observation(Some(old.clone()));
    source.records = 0;
    source.values_present = 0;
    source.dependent_references = 1;
    let mut state = NativeState {
        revision: "native-1".into(),
        observations: vec![source],
    };
    assert!(
        !assess("native-1", &[], std::slice::from_ref(&key), &state)
            .unwrap()
            .can_apply()
    );
    assert!(
        assess("native-1", &[], &[], &state).is_err(),
        "Unexpected observations cannot silently expand scope"
    );
    state.observations[0].dependent_references = 0;
    assert!(assess("native-1", &[], &[key], &state).unwrap().can_apply());
    state.observations[0].records = 3;
    state.observations[0].values_present = 3;
    for (complete, invalid, blockers) in [
        (false, 0, vec![]),
        (true, 1, vec![]),
        (true, 0, vec!["Unmapped required source semantics".into()]),
    ] {
        state.observations[0].validation_complete = complete;
        state.observations[0].invalid_values = invalid;
        state.observations[0].blockers = blockers;
        let mut next = old.clone();
        next.native["label"] = json!("Changed");
        assert!(
            !assess("native-1", &[next], &[], &state)
                .unwrap()
                .can_apply()
        );
    }
}
#[test]
fn stale_duplicate_and_incomplete_observations_cannot_produce_a_preview() {
    let current = definition(false);
    let state = NativeState {
        revision: "native-1".into(),
        observations: vec![observation(Some(current.clone()))],
    };
    assert!(assess("stale", std::slice::from_ref(&current), &[], &state).is_err());
    assert!(assess("native-1", &[current.clone(), current.clone()], &[], &state).is_err());
    let missing = NativeState {
        revision: "native-1".into(),
        observations: vec![],
    };
    assert!(assess("native-1", &[current], &[], &missing).is_err());
}
