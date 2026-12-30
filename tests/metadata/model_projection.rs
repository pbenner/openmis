use openmis_compatibility::openbis_7_0::model_projection::{SourceSemantics, project};
use openmis_domain::metadata::{bundle::ModelBundle, preview::DefinitionKind};
use serde_json::json;
fn bundle() -> ModelBundle {
    serde_json::from_str(include_str!(
        "../../fixtures/metadata/second-provider.bundle.json"
    ))
    .unwrap()
}
#[test]
fn complete_projection_preserves_declared_native_fields_and_nullable_ordering() {
    let b = bundle();
    let values = project(&b, SourceSemantics::NativeDeclarations).unwrap();
    assert_eq!(values.len(), 8);
    let score = values
        .iter()
        .find(|d| d.key.kind == DefinitionKind::Property && d.key.code == "QUALITY_SCORE")
        .unwrap();
    assert_eq!(score.native["data_type"], "INTEGER");
    assert_eq!(score.native["label"], "Quality score");
    let assignment = values
        .iter()
        .find(|d| d.key.kind == DefinitionKind::Assignment && d.key.code == "QUALITY_SCORE")
        .unwrap();
    assert!(assignment.constraints.required);
    assert_eq!(
        assignment.key.owner.as_deref(),
        Some("object:QUALITY_SPECIMEN")
    );
    let mut b = b;
    b.definitions.property_assignments[0].ordinal =
        openmis_domain::metadata::bundle::Nullable::Null;
    let null = project(&b, SourceSemantics::NativeDeclarations).unwrap();
    assert!(
        null.iter()
            .find(|d| d.key == assignment.key)
            .unwrap()
            .native["ordinal"]
            .is_null()
    );
}
#[test]
fn vocabulary_url_template_has_the_observed_native_source_uri_semantics() {
    let mut b = bundle();
    b.definitions.vocabularies[0].url_template =
        openmis_domain::metadata::bundle::Nullable::Value("urn:openmis:fixture:term".into());
    let targets = project(&b, SourceSemantics::NativeDeclarations).unwrap();
    assert_eq!(
        targets
            .iter()
            .find(|t| t.key.kind == DefinitionKind::Vocabulary)
            .unwrap()
            .native["url_template"],
        "urn:openmis:fixture:term"
    );
}
#[test]
fn native_field_limits_count_characters_and_metadata_retains_its_native_value_types() {
    let mut b = bundle();
    b.definitions.property_definitions[0].description.default = "ü".repeat(2000);
    assert!(project(&b, SourceSemantics::NativeDeclarations).is_ok());
    b.definitions.property_definitions[0]
        .description
        .default
        .push('ü');
    assert!(project(&b, SourceSemantics::NativeDeclarations).is_err());
    let mut value = serde_json::to_value(bundle()).unwrap();
    value["definitions"]["propertyDefinitions"][0]["nativeMetadata"] = json!([{"namespace":"openbis","key":"nested","value":{"value":"unsupported"},"required":false,"source":null}]);
    assert!(
        project(
            &serde_json::from_value(value).unwrap(),
            SourceSemantics::NativeDeclarations
        )
        .is_err()
    );
}
#[test]
fn bam_translations_follow_source_rendering_without_altering_units_or_annotations() {
    let mut value = serde_json::to_value(bundle()).unwrap();
    for array in ["entityTypes", "propertyDefinitions", "vocabularies"] {
        for item in value["definitions"][array].as_array_mut().unwrap() {
            item["ref"]["namespace"] = json!("bam-masterdata");
        }
    }
    // Test rendering in isolation; full reference/ancestry validation is a separate gate.
    value["definitions"]["propertyDefinitions"][0]["label"]["translations"] =
        json!({"de":"Qualität"});
    let b: ModelBundle = serde_json::from_value(value.clone()).unwrap();
    let result = project(&b, SourceSemantics::BamV0).unwrap();
    assert!(
        result
            .iter()
            .any(|d| d.native["label"] == "Quality score//Qualität")
    );
    value["definitions"]["propertyDefinitions"][0]["label"]["default"] = json!("Combined//Bereits");
    let b: ModelBundle = serde_json::from_value(value.clone()).unwrap();
    assert!(
        project(&b, SourceSemantics::BamV0)
            .unwrap()
            .iter()
            .any(|d| d.native["label"] == "Combined//Bereits")
    );
    value["definitions"]["propertyDefinitions"][0]["label"]["translations"]["fr"] =
        json!("Qualité");
    assert!(
        project(
            &serde_json::from_value(value).unwrap(),
            SourceSemantics::BamV0
        )
        .is_err()
    );
}
#[test]
fn unknown_required_semantics_namespace_alias_collisions_and_invalid_constraints_fail() {
    let mut b = bundle();
    let mut duplicate = b.definitions.property_definitions[0].clone();
    duplicate.r#ref.namespace.0 = "bam-masterdata".into();
    b.definitions.property_definitions.push(duplicate);
    assert!(project(&b, SourceSemantics::NativeDeclarations).is_err());
    let mut b = bundle();
    b.required_capabilities
        .push(openmis_domain::metadata::bundle::Capability(
            "unknown/capability/1".into(),
        ));
    assert!(project(&b, SourceSemantics::NativeDeclarations).is_err());
    let mut b = bundle();
    b.definitions.property_definitions[0]
        .multiplicity
        .unique_items = true;
    assert!(project(&b, SourceSemantics::NativeDeclarations).is_err());
}

#[test]
fn primitive_arrays_and_native_reference_sets_use_distinct_storage_semantics() {
    use openmis_domain::metadata::bundle::{MultiplicityMode, Nullable};
    let mut b = bundle();
    let m = &mut b.definitions.property_definitions[0].multiplicity;
    m.mode = MultiplicityMode::Multiple;
    m.min_items = Nullable::Value(0.into());
    m.item_nullable = true;
    let values = project(&b, SourceSemantics::NativeDeclarations).unwrap();
    let property = values
        .iter()
        .find(|d| d.key.kind == DefinitionKind::Property && d.key.code == "QUALITY_SCORE")
        .unwrap();
    assert_eq!(property.native["data_type"], "ARRAY_INTEGER");
    assert_eq!(property.native["multiple"], false);
    let m = &mut b.definitions.property_definitions[1].multiplicity;
    m.mode = MultiplicityMode::Multiple;
    m.unique_items = true;
    m.item_nullable = false;
    let values = project(&b, SourceSemantics::NativeDeclarations).unwrap();
    let property = values
        .iter()
        .find(|d| d.key.kind == DefinitionKind::Property && d.key.code == "QUALITY_STAGE")
        .unwrap();
    assert_eq!(property.native["data_type"], "CONTROLLEDVOCABULARY");
    assert_eq!(property.native["multiple"], true);
    b.definitions.property_definitions[1]
        .multiplicity
        .item_nullable = true;
    assert!(project(&b, SourceSemantics::NativeDeclarations).is_err());
}
