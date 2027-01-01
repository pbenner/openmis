use super::*;
use openmis_domain::search::{Kind, Multiplicity, Scalar, Value as SearchValue, ValueType};
use std::{cmp::Ordering, collections::BTreeMap};

fn schema() -> Schema {
    Schema::new(BTreeMap::from([
        ("SCORE".into(), ValueType::single(Kind::Integer)),
        ("TIME".into(), ValueType::single(Kind::Timestamp)),
        ("DATE".into(), ValueType::single(Kind::Date)),
        ("TEXT".into(), ValueType::single(Kind::Text)),
        (
            "V".into(),
            ValueType::vocabulary("TERMS".into(), Multiplicity::Single),
        ),
    ]))
    .unwrap()
}
fn prepare(value: Value) -> Result<PreparedQuery, Error> {
    PreparedQuery::new(
        &dto::SearchRequest::from_json(&value.to_string()).unwrap(),
        &schema(),
    )
}
fn entity(properties: Value) -> dto::Entity {
    dto::Entity::from_json(&json!({"id":"record-1","kind":"objects","code":"SPECIMEN","revision":"r1","properties":properties,"lifecycle":"active"}).to_string()).unwrap()
}
fn predicate(field: &str, value: Value) -> Value {
    json!({"filter":{"kind":"predicate","field":field,"operator":"eq","value":value}})
}

#[test]
fn typed_readiness_includes_nested_predicates_and_ordering_but_free_text_reads_all_fields() {
    let mut request = json!({
        "filter": {"kind":"all", "filters":[
            {"kind":"predicate","field":"code","operator":"is_set"},
            {"kind":"not","filter":{"kind":"any","filters":[
                {"kind":"predicate","field":"property:TIME","operator":"is_set"},
                {"kind":"predicate","field":"property:SCORE","operator":"is_null"}
            ]}}
        ]},
        "sort":[{"field":"property:SCORE","direction":"desc"},
                {"field":"property:DATE","direction":"asc"}]
    });
    let properties = |value: &Value| {
        let dto = dto::SearchRequest::from_json(&value.to_string()).unwrap();
        PreparedQuery::new(&dto, &schema()).unwrap();
        PreparedQuery::properties(&dto)
    };
    assert_eq!(
        properties(&request).unwrap(),
        ["property:DATE", "property:SCORE", "property:TIME"]
    );
    request["query"] = json!("anything");
    assert_eq!(properties(&request), None);
    assert!(properties(&json!({"query":""})).unwrap().is_empty());
}

#[test]
fn canonical_defaults_bind_equivalent_requests_without_the_continuation_token() {
    let default = prepare(json!({})).unwrap();
    assert_eq!(default.limit, 50);
    assert_eq!(default.kinds.len(), 5);
    let explicit=prepare(json!({"limit":50,"kinds":["datasets","objects","spaces","projects","collections"],"sort":[{"field":"id","direction":"asc"}],"query":"","cursor":"different-token"})).unwrap();
    assert_eq!(default.binding(), explicit.binding());
    assert_eq!(explicit.cursor.as_deref(), Some("different-token"));
    assert!(explicit.binding().get("cursor").is_none());
    assert_eq!(
        default
            .sort
            .terms()
            .map(|t| t.field.clone())
            .collect::<Vec<_>>(),
        [Field::Id]
    );
}

#[test]
fn type_filter_is_exact_even_when_free_text_matches_a_shared_prefix() {
    let exact = prepare(predicate(
        "type_code",
        json!({"kind":"text","value":"DEVICE_PART"}),
    ))
    .unwrap();
    let text = prepare(json!({"query":"VICE_PA"})).unwrap();
    for (code, expected) in [("DEVICE_PART", true), ("DEVICE_PART_INSTANCE", false)] {
        let mut item = entity(json!({}));
        item.type_code = Presence::Present(openmis_contracts::values::Nullable::Value(code.into()));
        let record = wire::record(&item).unwrap();
        assert_eq!(exact.matches(&record).unwrap(), expected);
        assert!(text.matches(&record).unwrap());
    }
}

#[test]
fn exact_public_values_reach_the_predicate_engine() {
    let q = prepare(predicate(
        "property:SCORE",
        json!({"kind":"integer","value":"9007199254740993"}),
    ))
    .unwrap();
    let r = wire::record(&entity(
        json!({"SCORE":{"kind":"integer","value":"9007199254740993"}}),
    ))
    .unwrap();
    assert!(q.filter.unwrap().matches(&r).unwrap());
    let r = wire::record(&entity(
        json!({"SCORE":{"kind":"integer","value":"9007199254740992"}}),
    ))
    .unwrap();
    let q = prepare(predicate(
        "property:SCORE",
        json!({"kind":"integer","value":"9007199254740993"}),
    ))
    .unwrap();
    assert!(!q.filter.unwrap().matches(&r).unwrap());
    let req = dto::SearchRequest::from_json(r#"{"limit":2.0}"#).unwrap();
    assert_eq!(PreparedQuery::new(&req, &schema()).unwrap().limit, 2);
}

#[test]
fn normalized_dates_offsets_and_fractional_instants_compare_without_string_order() {
    let q = prepare(predicate(
        "property:TIME",
        json!({"kind":"timestamp","value":"2024-01-02T03:04:05.000000001+01:00"}),
    ))
    .unwrap();
    let r = wire::record(&entity(
        json!({"TIME":{"kind":"timestamp","value":"2024-01-02T02:04:05.000000001Z"}}),
    ))
    .unwrap();
    assert!(q.filter.unwrap().matches(&r).unwrap());
    let q=prepare(json!({"filter":{"kind":"predicate","field":"property:DATE","operator":"gt","value":{"kind":"date","value":"2024-02-28"}}})).unwrap();
    let r = wire::record(&entity(
        json!({"DATE":{"kind":"date","value":"2024-02-29"}}),
    ))
    .unwrap();
    assert!(q.filter.unwrap().matches(&r).unwrap());
    let a = wire::scalar(&dto::ScalarValue::Timestamp {
        value: dto::Timestamp("2024-01-02T02:04:05.000000001Z".into()),
    })
    .unwrap();
    let b = wire::scalar(&dto::ScalarValue::Timestamp {
        value: dto::Timestamp("2024-01-02T02:04:05.000000002Z".into()),
    })
    .unwrap();
    assert_eq!(a.compare(&b).unwrap(), Ordering::Less);
    assert!(
        wire::scalar(&dto::ScalarValue::Date {
            value: "2023-02-29".into()
        })
        .is_err()
    );
}

#[test]
fn built_in_fields_map_canonical_display_name_and_immediate_parent_without_invention() {
    let mut e = entity(json!({"TEXT":null}));
    let missing = wire::record(&e).unwrap();
    assert!(missing.value(&Field::Name).is_none());
    assert!(missing.value(&Field::Location).is_none());
    assert_eq!(
        missing.value(&Field::Property("TEXT".into())).as_deref(),
        Some(&SearchValue::Null)
    );
    assert!(missing.value(&Field::Property("SCORE".into())).is_none());
    e.display_name = Presence::Present("Visible name · 測定".into());
    e.placement = Presence::Present(openmis_contracts::values::Nullable::Value(dto::Placement {
        kind: dto::PlacementKind::Space,
        parent_id: Presence::Present(dto::Id("space-1".into())),
    }));
    let r = wire::record(&e).unwrap();
    assert_eq!(
        r.value(&Field::Name).as_deref(),
        Some(&SearchValue::Scalar(Scalar::Text(
            "Visible name · 測定".into()
        )))
    );
    assert_eq!(
        r.value(&Field::Location).as_deref(),
        Some(&SearchValue::Scalar(Scalar::Text("space-1".into())))
    );
    assert_eq!(
        r.value(&Field::Code).as_deref(),
        Some(&SearchValue::Scalar(Scalar::Text("SPECIMEN".into())))
    );
}

#[test]
fn valid_wire_shape_does_not_authorize_unknown_fields_or_incompatible_values() {
    for (value, error) in [
        (
            predicate("property:UNKNOWN", json!({"kind":"text","value":"x"})),
            Error::UnknownProperty,
        ),
        (
            predicate("property:SCORE", json!({"kind":"text","value":"1"})),
            Error::WrongType,
        ),
        (
            predicate(
                "property:V",
                json!({"kind":"vocabulary","value":{"vocabulary_code":"OTHER","term_code":"X"}}),
            ),
            Error::WrongType,
        ),
        (
            json!({"filter":{"kind":"predicate","field":"property:SCORE","operator":"contains","value":{"kind":"integer","value":"1"}}}),
            Error::UnsupportedOperator,
        ),
        (
            json!({"sort":[{"field":"code","direction":"asc"},{"field":"code","direction":"desc"}]}),
            Error::InvalidSort,
        ),
    ] {
        assert!(matches!(prepare(value),Err(e) if e==error));
    }
    let scalar = dto::ScalarValue::Object {
        value: dto::EntityRef {
            kind: dto::EntityKind::Datasets,
            id: dto::Id("not-an-object".into()),
        },
    };
    assert_eq!(wire::scalar(&scalar), Err(Error::WrongType));
}
