use super::*;
use openmis_compatibility::openbis_7_0::NativeDefinition;
use openmis_contracts::{Wire, dto};
fn property(code: &str, internal: bool) -> PropertyDefinition {
    PropertyDefinition {
        code: code.into(),
        label: format!("Label {code}"),
        description: "Native description".into(),
        datatype: "VARCHAR".into(),
        multivalued: false,
        internal,
        vocabulary_code: None,
        reference_type_code: None,
        unit: None,
        metadata: Some("{\"integer\":9007199254740993}".into()),
        schema: None,
        transformation: Some("unexecuted transformation source".into()),
        revision: "native-property-revision".into(),
        annotations: vec![],
    }
}
fn assignment(code: &str, internal: bool) -> PropertyAssignment {
    PropertyAssignment {
        id: 1,
        definition: property(code, internal),
        required: true,
        internal,
        internal_namespace: internal,
        visible: true,
        editable: true,
        show_raw_value: false,
        unique: false,
        ordinal: 1,
        section: Some("Properties".into()),
        pattern: None,
        pattern_kind: None,
        pattern_regex: None,
        behavior: None,
        annotations: vec![],
        revision: "native-assignment-revision".into(),
    }
}
#[test]
fn definitions_preserve_native_metadata_and_keep_restricted_assignments_out_of_public_forms() {
    let p = property("VISIBLE", false);
    let value = definition(
        &Definition::Property(Box::new(NativeDefinition {
            technical_id: 1,
            entity: p.clone(),
        })),
        false,
    )
    .unwrap();
    dto::PropertyDefinition::from_json(&value.to_string()).unwrap();
    assert_eq!(value["label"], "Label VISIBLE");
    assert_eq!(value["metadata"], p.metadata.unwrap());
    assert!(
        !value
            .to_string()
            .contains("unexecuted transformation source")
    );
    let metadata: Value = serde_json::from_str(value["native_metadata"].as_str().unwrap()).unwrap();
    assert_eq!(
        metadata["transformation_sha256"].as_str().unwrap().len(),
        64
    );
    let t = EntityType {
        kind: EntityKind::Object,
        code: "TYPE".into(),
        description: None,
        internal: false,
        metadata: None,
        revision: "native-type-revision".into(),
        ancestry: vec![],
        groups: vec![],
        object_options: None,
        dataset_options: None,
        assignments: vec![
            assignment("VISIBLE", false),
            assignment("SECRET_INTERNAL", true),
        ],
        requirements: vec![Requirement::UniqueProperty {
            code: "SECRET_INTERNAL".into(),
        }],
        annotations: vec![],
    };
    let item = Definition::Type(Box::new(NativeDefinition {
        technical_id: 1,
        entity: t,
    }));
    let visible = definition(&item, false).unwrap();
    dto::EntityType::from_json(&visible.to_string()).unwrap();
    assert_eq!(visible["assignments"].as_array().unwrap().len(), 1);
    assert!(
        visible["required_behaviors"]
            .as_array()
            .unwrap()
            .contains(&json!("restricted_assignments"))
    );
    assert!(!visible.to_string().contains("SECRET_INTERNAL"));
    assert_eq!(
        definition(&item, true).unwrap()["assignments"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let term = Definition::Term(NativeDefinition {
        technical_id: 1,
        entity: VocabularyTerm {
            code: "CODE".into(),
            vocabulary_code: "VOCAB".into(),
            label: None,
            description: None,
            ordinal: 1,
            official: false,
            internal: false,
            revision: "native-term-revision".into(),
        },
    });
    let value = definition(&term, false).unwrap();
    dto::VocabularyTerm::from_json(&value.to_string()).unwrap();
    assert_eq!(value["label"], "CODE");
    assert_eq!(
        serde_json::from_str::<Value>(value["native_metadata"].as_str().unwrap()).unwrap()["native_label"],
        Value::Null
    );
}
