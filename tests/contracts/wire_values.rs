//! The Python schema oracle and Rust boundary consume the same independent corpus.

use openmis_contracts::{decode, values::StrongEtag};
use serde_json::{Value, json};

mod typed_roundtrip;

#[test]
fn typed_updates_distinguish_missing_null_and_empty() {
    use openmis_contracts::{
        Wire,
        dto::UpdateEntityRequest,
        values::{Nullable, Presence},
    };
    let absent = UpdateEntityRequest::from_json(r#"{"code":"new"}"#).unwrap();
    assert!(matches!(absent.description, Presence::Missing));
    let null = UpdateEntityRequest::from_json(r#"{"description":null}"#).unwrap();
    assert!(matches!(
        null.description,
        Presence::Present(Nullable::Null)
    ));
    let empty = UpdateEntityRequest::from_json(r#"{"description":""}"#).unwrap();
    assert!(matches!(empty.description, Presence::Present(Nullable::Value(ref v)) if v.is_empty()));
}

#[test]
fn all_schema_examples_and_negative_cases_obey_the_wire_contract() {
    let cases: Vec<Value> = serde_json::from_str(include_str!("wire-cases.json")).unwrap();
    for case in cases {
        let schema = case["schema"].as_str().unwrap();
        let text = serde_json::to_string(&case["value"]).unwrap();
        let result = decode(schema, &text);
        if case["valid"] == true {
            assert_eq!(
                result.unwrap_or_else(|e| panic!("{}: {e}", case["name"])),
                case["value"],
                "{}",
                case["name"]
            );
        } else {
            assert!(result.is_err(), "Accepted negative case {}", case["name"]);
        }
    }
}

#[test]
fn raw_json_numbers_do_not_pass_through_floating_point() {
    let schema = "model-bundle.schema.json#/$defs/JsonValue";
    let text = r#"{"large":9007199254740993123456789,"precise":1.00000000000000000001}"#;
    let value = decode(schema, text).unwrap();
    assert_eq!(value["large"].to_string(), "9007199254740993123456789");
    assert_eq!(value["precise"].to_string(), "1.00000000000000000001");
}

#[test]
fn updates_preserve_absent_null_and_empty() {
    let schema = "openapi.json#/components/schemas/UpdateEntityRequest";
    for value in [
        json!({"description": ""}),
        json!({"description": null}),
        json!({"code": ""}),
    ] {
        assert_eq!(decode(schema, &value.to_string()).unwrap(), value);
    }
}

#[test]
fn etags_require_one_strong_quoted_token_and_match_opaque_revisions() {
    let etag = StrongEtag::parse("\"AbC-123\"").unwrap();
    assert_eq!(etag.revision(), "AbC-123");
    assert_eq!(etag.to_string(), "\"AbC-123\"");
    for invalid in [
        "AbC",
        "W/\"AbC\"",
        "*",
        "\"a\", \"b\"",
        "\"a\r\nb\"",
        "\"a b\"",
    ] {
        assert!(StrongEtag::parse(invalid).is_err(), "{invalid:?}");
    }
}

#[test]
fn unsupported_schema_and_duplicate_keys_are_explicit_errors() {
    assert!(decode("unknown", "{}").is_err());
    assert!(
        decode(
            "openapi.json#/components/schemas/PropertyValue",
            r#"{"kind":"integer","kind":"text","value":"3"}"#
        )
        .is_err()
    );
}
