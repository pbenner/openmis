use super::*;
use openmis_contracts::values::{Nullable, Presence};
use openmis_domain::entities::history::{
    HistoryChange, HistoryEntry, HistoryValue, NativeHistoryOrigin,
};

#[test]
fn native_values_preserve_large_numbers_json_and_array_nulls() {
    for (datatype, value) in [
        ("INTEGER", ScalarValue::Integer("9007199254740993".into())),
        (
            "JSON",
            ScalarValue::Json("{\"n\":9007199254740993, \"absent\":null}".into()),
        ),
        ("REAL", ScalarValue::Real("NaN".into())),
    ] {
        let public = property(&PropertyValue {
            native_datatype: datatype.into(),
            multiplicity: Multiplicity::Single,
            values: vec![value.clone()],
        })
        .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&public.to_json().unwrap()).unwrap(),
            scalar(&value)
        );
    }
    let public = property(&PropertyValue {
        native_datatype: "ARRAY_INTEGER".into(),
        multiplicity: Multiplicity::OrderedArray,
        values: vec![
            ScalarValue::Null,
            ScalarValue::Integer("9007199254740993".into()),
        ],
    })
    .unwrap();
    assert_eq!(
        serde_json::to_value(public).unwrap(),
        json!({"kind":"array","element_kind":"integer","values":[null,{"kind":"integer","value":"9007199254740993"}]})
    );
    assert!(
        property(&PropertyValue {
            native_datatype: "UNKNOWN".into(),
            multiplicity: Multiplicity::OrderedArray,
            values: vec![]
        })
        .is_err()
    );
}
#[test]
fn history_preserves_missing_author_and_native_interval_without_inventing_event() {
    let source = HistoryEntry {
        id: "native-history".into(),
        entity_kind: "objects".into(),
        entity_id: "native-object".into(),
        actor_id: None,
        valid_from_unix_micros: 1_000_001,
        valid_until_unix_micros: Some(2_000_002),
        change: HistoryChange::Property {
            code: "P".into(),
            datatype: "JSON".into(),
            value: HistoryValue::Json("{\"n\":9007199254740993}".into()),
        },
        provenance: NativeHistoryOrigin {
            table: "sample_properties_history".into(),
            technical_id: 1,
            current_property: false,
        },
    };
    let public = history(&source).unwrap();
    assert_eq!(public.actor_id, Nullable::Null);
    assert!(public.changes.is_empty());
    let Presence::Present(native) = public.native_metadata else {
        panic!("interval metadata required")
    };
    let value: Value = serde_json::from_str(&native.0).unwrap();
    assert_eq!(value["valid_until"], "1970-01-01T00:00:02.000002Z");
    assert_eq!(value["state"]["value"]["value"], "{\"n\":9007199254740993}");
}
