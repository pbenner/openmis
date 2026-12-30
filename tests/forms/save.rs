use super::fixtures;
use openmis_contracts::{
    Wire, dto,
    values::{Nullable, Presence},
};
use openmis_ui::forms::{
    model::{FormModel, Guidance, InputMode},
    save::{Draft, Intent},
};
use openmis_ui::processes::Metadata;
use serde_json::json;
use std::sync::Arc;
fn existing() -> dto::Entity {
    dto::Entity::from_json(&json!({"id":"record/ü","kind":"objects","code":"SPECIMEN","revision":"old:1","type_code":"QUALITY_SPECIMEN","placement":{"kind":"space","parent_id":"LAB"},"properties":{"QUALITY_SCORE":{"kind":"integer","value":"7"},"QUALITY_STAGE":{"kind":"vocabulary","value":{"vocabulary_code":"QUALITY_STAGES","term_code":"RECEIVED"}}},"lifecycle":"active"}).to_string()).unwrap()
}
#[test]
fn edits_submit_only_changed_fields_and_keep_original_revision() {
    let (definition, properties) = fixtures::quality();
    let model = FormModel::derive(&definition, &properties, None).unwrap();
    let mut draft = Draft::new(model, Some(existing())).unwrap();
    assert_eq!(draft.inputs["QUALITY_SCORE"].text, "7");
    assert!(draft.intent(false).is_err());
    draft.inputs.get_mut("QUALITY_STAGE").unwrap().mode = InputMode::Unset;
    let Intent::Update {
        id,
        revision,
        input,
        ..
    } = draft.intent(false).unwrap()
    else {
        panic!("expected update")
    };
    assert_eq!(id, "record/ü");
    assert_eq!(revision, "old:1");
    let Presence::Present(props) = input.properties else {
        panic!("expected changed properties")
    };
    assert_eq!(props.0.len(), 1);
    assert_eq!(props.0["QUALITY_STAGE"], Nullable::Null);
    assert!(input.process_context.is_missing());
    assert!(input.code.is_missing());
    assert!(input.placement.is_missing());
}
#[test]
fn local_failure_retains_all_inputs_and_guided_context_is_capability_gated() {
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
    let mut draft = Draft::new(model, Some(existing())).unwrap();
    let score = draft.inputs.get_mut("QUALITY_SCORE").unwrap();
    score.mode = InputMode::Value;
    score.text = "bad integer".into();
    let saved = draft.inputs.clone();
    assert!(
        draft
            .intent(true)
            .unwrap_err()
            .contains_key("QUALITY_SCORE")
    );
    assert_eq!(saved, draft.inputs);
    draft.inputs.get_mut("QUALITY_SCORE").unwrap().text = "9007199254740993".into();
    assert!(draft.intent(false).unwrap_err().contains_key("_form"));
    let Intent::Update { input, .. } = draft.intent(true).unwrap() else {
        panic!("expected update")
    };
    assert_eq!(input.process_context, Presence::Present(context));
}
#[test]
fn create_requires_native_fields_and_generated_values_are_not_sent() {
    let (definition, properties) = fixtures::quality();
    let model = FormModel::derive(&definition, &properties, None).unwrap();
    let mut draft = Draft::new(model, None).unwrap();
    let errors = draft.intent(false).unwrap_err();
    for key in ["_code", "_placement", "QUALITY_SCORE"] {
        assert!(errors.contains_key(key), "{key}");
    }
    draft.code = "NEW".into();
    draft.placement = Some(dto::Placement {
        kind: dto::PlacementKind::Space,
        parent_id: Presence::Present(dto::Id("LAB".into())),
    });
    let score = draft.inputs.get_mut("QUALITY_SCORE").unwrap();
    score.mode = InputMode::Value;
    score.text = "1".into();
    let Intent::Create { input, .. } = draft.intent(false).unwrap() else {
        panic!("expected create")
    };
    assert_eq!(input.code, Presence::Present("NEW".into()));
    let mut generated = fixtures::assignment("GENERATED", "1", true);
    generated["native_metadata"] =
        json!(json!({"behavior":{"kind":"DYNAMIC_PROPERTY"}}).to_string());
    let model = FormModel::derive(
        &fixtures::native_type(vec![generated]),
        &[fixtures::property("GENERATED", "INTEGER")],
        None,
    )
    .unwrap();
    let mut draft = Draft::new(model, None).unwrap();
    draft.code = "NEW".into();
    draft.placement = Some(dto::Placement {
        kind: dto::PlacementKind::Shared,
        parent_id: Presence::Missing,
    });
    let Intent::Create { input, .. } = draft.intent(false).unwrap() else {
        panic!("expected create")
    };
    let Presence::Present(props) = input.properties else {
        panic!("expected props")
    };
    assert!(props.0.is_empty());
}

#[test]
fn accepted_or_recovering_operations_never_become_successful_form_results() {
    let (definition, properties) = fixtures::quality();
    let mut draft = Draft::new(
        FormModel::derive(&definition, &properties, None).unwrap(),
        Some(existing()),
    )
    .unwrap();
    let score = draft.inputs.get_mut("QUALITY_SCORE").unwrap();
    score.mode = InputMode::Value;
    score.text = "8".into();
    let intent = draft.intent(false).unwrap();
    for state in [
        "queued",
        "accepted",
        "preparing",
        "prepared",
        "commit_decided",
        "committing",
        "recovering",
        "failed",
        "cancelled",
        "completed",
    ] {
        let mut operation=dto::Operation::from_json(&json!({"id":"save","revision":"1","operation_id":"update_entity","state":"completed","accepted_at":"2026-12-29T00:00:00Z","updated_at":"2026-12-29T00:00:00Z","cancellable":false,"result":{"kind":"entity","value":serde_json::to_value(existing()).unwrap()}}).to_string()).unwrap();
        // A prematurely attached result cannot make an unfinished operation successful.
        operation.state = serde_json::from_value(json!(state)).unwrap();
        assert_eq!(
            intent.result(&operation).is_some(),
            state == "completed",
            "{state}"
        );
    }
}

#[test]
fn relation_requests_distinguish_reference_properties_from_parent_child_edges() {
    use openmis_ui::relations::request;
    let mut assignment = fixtures::assignment("LINK", "1", false);
    assignment["multivalued"] = json!(true);
    let mut property = fixtures::property("LINK", "SAMPLE");
    property.multivalued = Presence::Present(true);
    property.reference_type_code = Presence::Present(Nullable::Value("QUALITY_SPECIMEN".into()));
    let model =
        FormModel::derive(&fixtures::native_type(vec![assignment]), &[property], None).unwrap();
    let source = existing();
    let mut target = existing();
    target.id.0 = "target".into();
    let semantic = request(
        &source,
        &target,
        dto::RelationKind::SemanticReference,
        Some("LINK"),
        Some(&model),
    )
    .unwrap();
    assert_eq!(semantic.property_code, Presence::Present("LINK".into()));
    assert_eq!(semantic.kind, dto::RelationKind::SemanticReference);
    let edge = request(&source, &target, dto::RelationKind::ParentChild, None, None).unwrap();
    assert!(edge.property_code.is_missing());
    assert_eq!(edge.source.id, source.id);
    assert_eq!(edge.target.id, target.id);
    assert!(request(&source, &source, dto::RelationKind::ParentChild, None, None).is_err());
    assert!(
        request(
            &source,
            &target,
            dto::RelationKind::ParentChild,
            Some("LINK"),
            Some(&model)
        )
        .is_err()
    );
    assert!(
        request(
            &source,
            &target,
            dto::RelationKind::SemanticReference,
            None,
            Some(&model)
        )
        .is_err()
    );
    target.type_code = Presence::Present(Nullable::Value("OTHER".into()));
    assert!(
        request(
            &source,
            &target,
            dto::RelationKind::SemanticReference,
            Some("LINK"),
            Some(&model)
        )
        .is_err()
    );
}
