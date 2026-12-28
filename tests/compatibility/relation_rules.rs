use openmis_domain::{
    entities::values::{Multiplicity, PropertyValue, ScalarValue},
    metadata::definitions::EntityKind,
    relations::{Endpoint, RelationInput, RelationKind, RelationViolation, semantic_edit},
};

#[test]
fn native_relation_ids_preserve_native_keys_and_reject_aliases() {
    use openmis_compatibility::openbis_7_0::relations::NativeRelationKey;
    for key in [
        NativeRelationKey::Semantic {
            owner: EntityKind::Collection,
            property: 1,
        },
        NativeRelationKey::Semantic {
            owner: EntityKind::Object,
            property: i64::MAX,
        },
        NativeRelationKey::Semantic {
            owner: EntityKind::Dataset,
            property: 42,
        },
        NativeRelationKey::ObjectProvenance(12),
        NativeRelationKey::DatasetProvenance {
            parent: 8,
            child: 9,
            relationship: 1,
        },
    ] {
        let id = key.encode().unwrap();
        assert!(id.len() <= 512);
        assert_eq!(NativeRelationKey::parse(&id).unwrap(), key);
        assert!(NativeRelationKey::parse(&id.to_ascii_uppercase()).is_err());
    }
    for id in [
        "",
        "rel1-po-0",
        "rel1-po-01",
        "rel1-po--1",
        "rel1-po-+1",
        "rel1-so-9223372036854775808",
        "rel1-pd-1-2",
        "rel1-pd-1-2-3-4",
        "rel1-po-1 ",
        "rel1-sc-١",
    ] {
        assert!(NativeRelationKey::parse(id).is_err(), "{id}");
    }
    assert!(NativeRelationKey::ObjectProvenance(-1).encode().is_err());
}

fn endpoint(kind: EntityKind, id: &str) -> Endpoint {
    Endpoint {
        kind,
        id: id.into(),
    }
}
#[test]
fn semantic_references_and_provenance_have_distinct_shapes() {
    let semantic = RelationInput {
        kind: RelationKind::SemanticReference,
        source: endpoint(EntityKind::Collection, "collection"),
        target: endpoint(EntityKind::Object, "object"),
        property_code: Some("REFERENCE".into()),
    };
    assert_eq!(semantic.validate_shape(), Ok(()));
    assert_eq!(
        RelationInput {
            property_code: None,
            ..semantic.clone()
        }
        .validate_shape(),
        Err(RelationViolation::Invalid)
    );
    assert_eq!(
        RelationInput {
            target: endpoint(EntityKind::Dataset, "data"),
            ..semantic.clone()
        }
        .validate_shape(),
        Err(RelationViolation::Invalid)
    );
    let self_reference = RelationInput {
        source: endpoint(EntityKind::Object, "object"),
        ..semantic.clone()
    };
    assert_eq!(
        self_reference.validate_shape(),
        Ok(()),
        "Reference type constraints are checked against the actual metadata definition"
    );
    let provenance = RelationInput {
        kind: RelationKind::ParentChild,
        source: endpoint(EntityKind::Object, "parent"),
        target: endpoint(EntityKind::Object, "child"),
        property_code: None,
    };
    assert_eq!(provenance.validate_shape(), Ok(()));
    assert_eq!(
        RelationInput {
            property_code: Some("REFERENCE".into()),
            ..provenance.clone()
        }
        .validate_shape(),
        Err(RelationViolation::Invalid)
    );
    assert_eq!(
        RelationInput {
            target: endpoint(EntityKind::Dataset, "child"),
            ..provenance.clone()
        }
        .validate_shape(),
        Err(RelationViolation::Invalid)
    );
    assert_eq!(
        RelationInput {
            target: provenance.source.clone(),
            ..provenance
        }
        .validate_shape(),
        Err(RelationViolation::Cycle)
    );
    assert_eq!(
        RelationInput {
            source: endpoint(EntityKind::Collection, "collection"),
            target: endpoint(EntityKind::Collection, "other"),
            kind: RelationKind::ParentChild,
            property_code: None
        }
        .validate_shape(),
        Err(RelationViolation::Invalid)
    );
}
#[test]
fn semantic_edits_preserve_cardinality_and_unrelated_members() {
    let one = semantic_edit(None, Multiplicity::Single, "first", true)
        .unwrap()
        .unwrap();
    assert_eq!(one.native_datatype, "SAMPLE");
    assert_eq!(
        semantic_edit(Some(&one), Multiplicity::Single, "second", true),
        Err(RelationViolation::Cardinality)
    );
    assert_eq!(
        semantic_edit(Some(&one), Multiplicity::Single, "first", true),
        Err(RelationViolation::AlreadyExists)
    );
    assert_eq!(
        semantic_edit(Some(&one), Multiplicity::Single, "second", false),
        Err(RelationViolation::NotFound)
    );
    assert_eq!(
        semantic_edit(Some(&one), Multiplicity::Single, "first", false),
        Ok(None)
    );
    let many = PropertyValue {
        native_datatype: "SAMPLE".into(),
        multiplicity: Multiplicity::UnorderedSet,
        values: vec![
            ScalarValue::Object("z".into()),
            ScalarValue::Object("a".into()),
        ],
    };
    let added = semantic_edit(Some(&many), Multiplicity::UnorderedSet, "b", true)
        .unwrap()
        .unwrap();
    assert_eq!(
        added.values,
        vec![
            ScalarValue::Object("z".into()),
            ScalarValue::Object("a".into()),
            ScalarValue::Object("b".into())
        ]
    );
    assert_eq!(
        semantic_edit(Some(&added), Multiplicity::UnorderedSet, "b", false).unwrap(),
        Some(many)
    );
    assert_eq!(
        semantic_edit(None, Multiplicity::OrderedArray, "a", true),
        Err(RelationViolation::Invalid)
    );
    let invalid = PropertyValue {
        native_datatype: "VARCHAR".into(),
        multiplicity: Multiplicity::Single,
        values: vec![ScalarValue::Text("a".into())],
    };
    assert_eq!(
        semantic_edit(Some(&invalid), Multiplicity::Single, "a", true),
        Err(RelationViolation::Invalid)
    );
}
