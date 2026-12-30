//! Guided-form observations: canonical metadata, source constraints and exact edits.
use openmis_contracts::{
    Wire, dto,
    values::{Nullable, Presence},
};
use openmis_ui::{
    forms::model::{FormModel, Guidance, InputMode},
    processes::Metadata,
};
use serde_json::json;
use std::sync::Arc;
#[path = "../forms/fixtures.rs"]
mod fixtures;

#[test]
fn native_labels_help_units_sections_and_numeric_order_are_preserved() {
    let (definition, mut properties) = fixtures::quality();
    properties[1].unit = Presence::Present(Nullable::Value("µm".into()));
    let model = FormModel::derive(&definition, &properties, None).unwrap();
    assert_eq!(model.label, "Quality specimen");
    assert_eq!(
        model
            .fields
            .iter()
            .map(|f| f.code.as_str())
            .collect::<Vec<_>>(),
        ["QUALITY_SCORE", "QUALITY_STAGE"]
    );
    let score = model.field("QUALITY_SCORE").unwrap();
    assert_eq!(score.label, "Assigned QUALITY_SCORE");
    assert_eq!(score.help, "Assignment help");
    assert_eq!(score.section.as_deref(), Some("Measurement"));
    assert_eq!(score.unit.as_deref(), Some("µm"));
    assert!(score.required && score.source_required && !score.process_required && score.editable);
    assert_eq!(
        model.field("QUALITY_STAGE").unwrap().vocabulary.as_deref(),
        Some("QUALITY_STAGES")
    );
}

#[test]
fn generated_managed_and_hidden_fields_never_become_editable_by_visibility_flags() {
    let mut generated = fixtures::assignment("GENERATED", "1", true);
    generated["native_metadata"] =
        json!(json!({"internal":false,"behavior":{"kind":"DYNAMIC_PROPERTY"}}).to_string());
    let mut managed = fixtures::assignment("MANAGED", "2", false);
    managed["native_metadata"] =
        json!(json!({"internal":false,"behavior":{"kind":"MANAGED_PROPERTY"}}).to_string());
    let mut hidden = fixtures::assignment("HIDDEN", "3", false);
    hidden["visible"] = json!(false);
    let mut definition = fixtures::native_type(vec![generated, managed, hidden]);
    definition.required_behaviors = vec!["generated_code".into()];
    definition.native_metadata=Presence::Present(dto::JsonText(json!({"internal":false,"object_options":{"auto_generated_code":true,"generated_code_prefix":"SP"}}).to_string()));
    let properties = [
        fixtures::property("GENERATED", "INTEGER"),
        fixtures::property("MANAGED", "VARCHAR"),
        fixtures::property("HIDDEN", "VARCHAR"),
    ];
    let model = FormModel::derive(&definition, &properties, None).unwrap();
    assert!(model.generated_code);
    assert_eq!(model.code_prefix.as_deref(), Some("SP"));
    assert!(model.field("GENERATED").unwrap().generated);
    for code in ["GENERATED", "MANAGED", "HIDDEN"] {
        assert!(!model.field(code).unwrap().editable, "{code}");
    }
    assert!(!model.field("HIDDEN").unwrap().visible);
}

#[test]
fn a_published_node_can_require_more_information_without_weakening_native_requirements() {
    let (definition, properties) = fixtures::quality();
    let (process, context) = fixtures::process();
    let mut metadata = Metadata::default();
    metadata.insert(Arc::new(fixtures::release())).unwrap();
    let model = FormModel::derive(
        &definition,
        &properties,
        Some(Guidance {
            process: &process,
            context: &context,
            metadata: &metadata,
        }),
    )
    .unwrap();
    assert_eq!(model.process_context.as_ref(), Some(&context));
    let score = model.field("QUALITY_SCORE").unwrap();
    assert!(score.required && score.source_required && !score.process_required);
    let stage = model.field("QUALITY_STAGE").unwrap();
    assert!(stage.required && !stage.source_required && stage.process_required);
    assert_eq!(
        model.placements,
        [
            dto::PlacementKind::Space,
            dto::PlacementKind::Project,
            dto::PlacementKind::Collection
        ]
    );
    for change in [
        "draft", "revision", "node", "role", "type", "release", "pending",
    ] {
        let mut p = process.clone();
        let mut c = context.clone();
        match change {
            "draft" => p.state = dto::ProcessDefinitionState::Draft,
            "revision" => c.process_revision.0 = "newer".into(),
            "node" => c.node_id.0 = "missing".into(),
            "role" => c.binding_role = dto::ProcessSubmissionContextBindingRole::Input,
            "type" => c.binding.type_code = "OTHER".into(),
            "release" => c.binding.schema_release_id.0 = "different".into(),
            _ => p.proposal_ids.push(dto::Id("pending".into())),
        }
        assert!(
            FormModel::derive(
                &definition,
                &properties,
                Some(Guidance {
                    process: &p,
                    context: &c,
                    metadata: &metadata
                })
            )
            .is_err(),
            "{change}"
        );
    }
}

#[test]
fn provider_withdrawal_keeps_approved_published_forms_usable() {
    let (definition, properties) = fixtures::quality();
    let (process, context) = fixtures::process();
    for availability in [
        dto::SchemaCatalogEntryAvailability::Active,
        dto::SchemaCatalogEntryAvailability::Available,
        dto::SchemaCatalogEntryAvailability::Withdrawn,
        dto::SchemaCatalogEntryAvailability::Blocked,
    ] {
        let mut release = fixtures::release();
        release.entry.availability = availability.clone();
        let mut metadata = Metadata::default();
        metadata.insert(Arc::new(release)).unwrap();
        let result = FormModel::derive(
            &definition,
            &properties,
            Some(Guidance {
                process: &process,
                context: &context,
                metadata: &metadata,
            }),
        );
        if availability == dto::SchemaCatalogEntryAvailability::Blocked {
            assert!(result.is_err());
            continue;
        }
        let model = result.expect("An approved published process retains its pinned model");
        assert_eq!(model.process_context.as_ref(), Some(&context));
        let score = model.field("QUALITY_SCORE").unwrap();
        assert!(score.required && score.source_required);
        let stage = model.field("QUALITY_STAGE").unwrap();
        assert!(stage.required && stage.process_required);

        let mut changed_properties = properties.clone();
        changed_properties[1].datatype = "REAL".into();
        assert!(
            FormModel::derive(
                &definition,
                &changed_properties,
                Some(Guidance {
                    process: &process,
                    context: &context,
                    metadata: &metadata,
                }),
            )
            .is_err()
        );
    }
}

#[test]
fn incomplete_ambiguous_or_unknown_definitions_cannot_produce_guessed_controls() {
    let (definition, properties) = fixtures::quality();
    assert!(FormModel::derive(&definition, &properties[..1], None).is_err());
    let mut duplicate = properties.clone();
    duplicate.push(properties[0].clone());
    assert!(FormModel::derive(&definition, &duplicate, None).is_err());
    let mut unknown = properties.clone();
    unknown[1].datatype = "FUTURE_REQUIRED_TYPE".into();
    assert!(FormModel::derive(&definition, &unknown, None).is_err());
    let mut malformed = definition.clone();
    malformed.native_metadata = Presence::Present(dto::JsonText("[]".into()));
    assert!(FormModel::derive(&malformed, &properties, None).is_err());
}

#[test]
fn exact_values_survive_edit_controls_without_floating_point_or_null_coercion() {
    for (datatype, value) in [
        (
            "INTEGER",
            json!({"kind":"integer","value":"9007199254740993"}),
        ),
        (
            "REAL",
            json!({"kind":"real","value":"1.00000000000000000001"}),
        ),
        ("REAL", json!({"kind":"real","value":"-0.0"})),
        ("REAL", json!({"kind":"real","value":"NaN"})),
        ("VARCHAR", json!({"kind":"text","value":""})),
        (
            "MULTILINE_VARCHAR",
            json!({"kind":"text","value":"Größe\n測定"}),
        ),
        (
            "JSON",
            json!({"kind":"json","value":"{\"n\":900719925474099312345,\"v\":1.00000000000000000001}"}),
        ),
        ("JSON", json!({"kind":"json","value":"null"})),
        ("DATE", json!({"kind":"date","value":"2024-02-29"})),
        (
            "TIMESTAMP",
            json!({"kind":"timestamp","value":"2026-12-29T10:11:12.123456+01:00"}),
        ),
        ("BOOLEAN", json!({"kind":"boolean","value":false})),
        (
            "ARRAY_INTEGER",
            json!({"kind":"array","element_kind":"integer","values":[null,{"kind":"integer","value":"9007199254740993"}]}),
        ),
        (
            "ARRAY_VARCHAR",
            json!({"kind":"array","element_kind":"text","values":[]}),
        ),
    ] {
        let definition = fixtures::native_type(vec![fixtures::assignment("VALUE", "1", false)]);
        let model =
            FormModel::derive(&definition, &[fixtures::property("VALUE", datatype)], None).unwrap();
        let field = model.field("VALUE").unwrap();
        let value = dto::PropertyValue::from_json(&value.to_string()).unwrap();
        let original = Presence::Present(Nullable::Value(value));
        let mut input = field.format_value(&original).unwrap();
        assert_eq!(field.parse_input(&input).unwrap(), original, "{datatype}");
        input.mode = InputMode::Unchanged;
        assert!(matches!(
            field.parse_input(&input).unwrap(),
            Presence::Missing
        ));
        input.mode = InputMode::Unset;
        assert!(matches!(
            field.parse_input(&input).unwrap(),
            Presence::Present(Nullable::Null)
        ));
    }
}

#[test]
fn reference_and_multivalue_controls_keep_their_declared_targets_and_cardinality() {
    let mut a = fixtures::assignment("LINK", "1", false);
    a["multivalued"] = json!(true);
    let mut p = fixtures::property("LINK", "SAMPLE");
    p.multivalued = Presence::Present(true);
    p.reference_type_code = Presence::Present(Nullable::Value("TARGET".into()));
    let model = FormModel::derive(&fixtures::native_type(vec![a]), &[p], None).unwrap();
    let field = model.field("LINK").unwrap();
    assert!(field.multivalued);
    assert_eq!(field.datatype, "SAMPLE");
    assert_eq!(field.reference_type.as_deref(), Some("TARGET"));
    let original=Presence::Present(Nullable::Value(dto::PropertyValue::from_json(r#"{"kind":"array","element_kind":"object","values":[{"kind":"object","value":{"kind":"objects","id":"id/ü"}}]}"#).unwrap()));
    assert_eq!(
        field
            .parse_input(&field.format_value(&original).unwrap())
            .unwrap(),
        original
    );
}

#[test]
fn guided_multiline_metadata_matches_the_native_multiline_control() {
    let (definition, mut properties) = fixtures::quality();
    let stage = properties
        .iter_mut()
        .find(|p| p.code == "QUALITY_STAGE")
        .unwrap();
    stage.datatype = "MULTILINE_VARCHAR".into();
    stage.vocabulary_code = Presence::Present(Nullable::Null);
    let mut release = fixtures::release();
    let source = release
        .bundle
        .0
        .definitions
        .property_definitions
        .iter_mut()
        .find(|p| p.r#ref.code.0 == "QUALITY_STAGE")
        .unwrap();
    source.data_type = openmis_contracts::bundle::PropertyDefinitionDataType::MULTILINEVARCHAR;
    source.vocabulary = Nullable::Null;
    let mut metadata = Metadata::default();
    metadata.insert(Arc::new(release)).unwrap();
    let (process, context) = fixtures::process();
    let model = FormModel::derive(
        &definition,
        &properties,
        Some(Guidance {
            process: &process,
            context: &context,
            metadata: &metadata,
        }),
    )
    .unwrap();
    assert_eq!(
        openmis_ui::forms::fields::control_kind(model.field("QUALITY_STAGE").unwrap()),
        openmis_ui::forms::fields::ControlKind::Multiline
    );
}

#[test]
fn an_unselected_choice_is_not_a_value_even_when_the_field_is_in_set_mode() {
    use openmis_ui::forms::model::Input;
    for datatype in ["CONTROLLEDVOCABULARY", "SAMPLE"] {
        let mut property = fixtures::property("CHOICE", datatype);
        property.vocabulary_code = Presence::Present(Nullable::Value("STAGES".into()));
        property.reference_type_code = Presence::Present(Nullable::Value("TARGET".into()));
        let definition = fixtures::native_type(vec![fixtures::assignment("CHOICE", "1", true)]);
        let model = FormModel::derive(&definition, &[property], None).unwrap();
        let field = model.field("CHOICE").unwrap();
        let input = Input {
            mode: InputMode::Value,
            ..Input::default()
        };
        assert!(field.parse_input(&input).is_err(), "{datatype}");
        let selected = Input {
            text: "SELECTED".into(),
            ..input
        };
        assert!(field.parse_input(&selected).is_ok(), "{datatype}");
    }
}

#[test]
fn edited_text_is_reparsed_and_invalid_values_are_reported_without_coercion() {
    use openmis_ui::forms::model::Input;
    for (datatype, valid, invalid, expected) in [
        (
            "INTEGER",
            "900719925474099312345",
            "1.5",
            json!({"kind":"integer","value":"900719925474099312345"}),
        ),
        (
            "REAL",
            "-0.0",
            "1,25",
            json!({"kind":"real","value":"-0.0"}),
        ),
        (
            "BOOLEAN",
            "false",
            "",
            json!({"kind":"boolean","value":false}),
        ),
        (
            "JSON",
            "{\"x\":900719925474099312345}",
            "{broken}",
            json!({"kind":"json","value":"{\"x\":900719925474099312345}"}),
        ),
    ] {
        let model = FormModel::derive(
            &fixtures::native_type(vec![fixtures::assignment("VALUE", "1", false)]),
            &[fixtures::property("VALUE", datatype)],
            None,
        )
        .unwrap();
        let field = model.field("VALUE").unwrap();
        let mut input = Input {
            mode: InputMode::Value,
            text: valid.into(),
            ..Input::default()
        };
        assert_eq!(
            field.parse_input(&input).unwrap(),
            Presence::Present(Nullable::Value(
                dto::PropertyValue::from_json(&expected.to_string()).unwrap()
            ))
        );
        input.text = invalid.into();
        assert!(field.parse_input(&input).is_err(), "{datatype}");
        assert_eq!(input.text, invalid);
        input.wire_kind = "object".into();
        assert!(field.parse_input(&input).is_err());
    }
}

#[test]
fn native_and_source_required_constraints_accumulate_and_drift_is_rejected() {
    let (mut definition, mut properties) = fixtures::quality();
    definition.assignments[1].required = false;
    let (process, context) = fixtures::process();
    let mut metadata = Metadata::default();
    metadata.insert(Arc::new(fixtures::release())).unwrap();
    let derive = |d: &dto::EntityType, p: &[dto::PropertyDefinition]| {
        FormModel::derive(
            d,
            p,
            Some(Guidance {
                process: &process,
                context: &context,
                metadata: &metadata,
            }),
        )
    };
    let model = derive(&definition, &properties).unwrap();
    assert!(model.field("QUALITY_SCORE").unwrap().source_required);
    assert!(
        model
            .field("QUALITY_SCORE")
            .unwrap()
            .parse_input(&openmis_ui::forms::model::Input {
                mode: InputMode::Unset,
                ..Default::default()
            })
            .is_err()
    );
    properties[1].datatype = "REAL".into();
    assert!(derive(&definition, &properties).is_err());
    properties[1].datatype = "INTEGER".into();
    properties[0].vocabulary_code = Presence::Present(Nullable::Value("OTHER".into()));
    assert!(derive(&definition, &properties).is_err());
}

#[path = "../forms/save.rs"]
mod save_tests;

#[test]
fn shared_process_selection_pins_the_published_node_role_and_canonical_type() {
    use openmis_contracts::process_context::{SelectionError, select};
    let (process, context) = fixtures::process();
    assert_eq!(
        select(
            &process,
            &context,
            dto::EntityKind::Objects,
            "QUALITY_SPECIMEN"
        )
        .unwrap()
        .id,
        context.node_id
    );
    let mut stale = context.clone();
    stale.process_revision.0 = "published:2".into();
    assert_eq!(
        select(
            &process,
            &stale,
            dto::EntityKind::Objects,
            "QUALITY_SPECIMEN"
        ),
        Err(SelectionError::Unavailable)
    );
    let mut missing = context.clone();
    missing.node_id.0 = "missing".into();
    assert_eq!(
        select(
            &process,
            &missing,
            dto::EntityKind::Objects,
            "QUALITY_SPECIMEN"
        ),
        Err(SelectionError::Unavailable)
    );
    assert_eq!(
        select(&process, &context, dto::EntityKind::Objects, "OTHER"),
        Err(SelectionError::Invalid)
    );
    assert_eq!(
        select(
            &process,
            &context,
            dto::EntityKind::Spaces,
            "QUALITY_SPECIMEN"
        ),
        Err(SelectionError::Invalid)
    );
    let mut wrong_role = context.clone();
    wrong_role.binding_role = dto::ProcessSubmissionContextBindingRole::Input;
    assert_eq!(
        select(
            &process,
            &wrong_role,
            dto::EntityKind::Objects,
            "QUALITY_SPECIMEN"
        ),
        Err(SelectionError::Invalid)
    );
    let mut draft = process.clone();
    draft.state = dto::ProcessDefinitionState::Draft;
    assert_eq!(
        select(
            &draft,
            &context,
            dto::EntityKind::Objects,
            "QUALITY_SPECIMEN"
        ),
        Err(SelectionError::Unavailable)
    );
    let mut pending = process.clone();
    pending.proposal_ids.push(dto::Id("unapproved".into()));
    assert_eq!(
        select(
            &pending,
            &context,
            dto::EntityKind::Objects,
            "QUALITY_SPECIMEN"
        ),
        Err(SelectionError::Invalid)
    );
}

#[test]
fn process_picker_lists_only_explicit_published_bindings_for_this_record_kind() {
    use openmis_ui::forms::process_binding::choices;
    let (mut process, context) = fixtures::process();
    let list = choices(
        &process,
        &dto::EntityKind::Objects,
        Some("QUALITY_SPECIMEN"),
    );
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].1, context);
    assert!(choices(&process, &dto::EntityKind::Objects, Some("OTHER")).is_empty());
    assert!(choices(&process, &dto::EntityKind::Datasets, None).is_empty());
    process.state = dto::ProcessDefinitionState::Draft;
    assert!(choices(&process, &dto::EntityKind::Objects, None).is_empty());
}

#[test]
fn retained_withdrawn_releases_still_require_the_exact_published_context() {
    let (definition, properties) = fixtures::quality();
    let (process, context) = fixtures::process();
    let mut release = fixtures::release();
    release.entry.availability = dto::SchemaCatalogEntryAvailability::Withdrawn;
    let mut metadata = Metadata::default();
    metadata.insert(Arc::new(release)).unwrap();
    for change in ["draft", "pending", "revision", "release"] {
        let mut process = process.clone();
        let mut context = context.clone();
        match change {
            "draft" => process.state = dto::ProcessDefinitionState::Draft,
            "pending" => process.proposal_ids.push(dto::Id("unapproved".into())),
            "revision" => context.process_revision.0 = "different".into(),
            _ => context.binding.schema_release_id.0 = "different".into(),
        }
        assert!(
            FormModel::derive(
                &definition,
                &properties,
                Some(Guidance {
                    process: &process,
                    context: &context,
                    metadata: &metadata
                })
            )
            .is_err(),
            "{change}"
        );
    }
}

#[test]
fn dataset_registration_reuses_required_exact_metadata_without_a_record_code() {
    use openmis_ui::forms::save::Draft;
    let (mut definition, properties) = fixtures::quality();
    definition.kind = dto::EntityKind::Datasets;
    let model = FormModel::derive(&definition, &properties, None).unwrap();
    let mut draft = Draft::new(model, None).unwrap();
    let owner = dto::EntityRef {
        kind: dto::EntityKind::Objects,
        id: dto::Id("owner".into()),
    };
    assert!(
        draft
            .registration_target(owner.clone(), false)
            .unwrap_err()
            .contains_key("QUALITY_SCORE")
    );
    let field = draft.inputs.get_mut("QUALITY_SCORE").unwrap();
    field.text = "9007199254740993".into();
    let target = draft.registration_target(owner, false).unwrap();
    let json = serde_json::to_value(target).unwrap();
    assert_eq!(
        json["properties"]["QUALITY_SCORE"],
        json!({"kind":"integer","value":"9007199254740993"})
    );
    assert!(json.get("code").is_none());
    assert!(
        draft
            .registration_target(
                dto::EntityRef {
                    kind: dto::EntityKind::Spaces,
                    id: dto::Id("space".into())
                },
                false
            )
            .is_err()
    );
}
