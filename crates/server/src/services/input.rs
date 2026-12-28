//! Lossless wire-to-native values. Datatype/multiplicity arguments must come from
//! the locked native definition, never from a caller's claimed property metadata.
use openmis_compatibility::openbis_7_0::mutations::MutationError;
use openmis_contracts::{Wire, dto, values::Nullable};
use openmis_domain::entities::values::{Multiplicity, PropertyValue, ScalarValue};

fn native_kind(datatype: &str) -> Result<&'static str, MutationError> {
    Ok(match datatype {
        "VARCHAR" | "ARRAY_STRING" => "text",
        "MULTILINE_VARCHAR" => "multiline_text",
        "INTEGER" | "ARRAY_INTEGER" => "integer",
        "REAL" | "ARRAY_REAL" => "real",
        "BOOLEAN" => "boolean",
        "DATE" => "date",
        "TIMESTAMP" | "ARRAY_TIMESTAMP" => "timestamp",
        "HYPERLINK" => "hyperlink",
        "XML" => "xml",
        "JSON" => "json",
        "CONTROLLEDVOCABULARY" => "vocabulary",
        "SAMPLE" => "object",
        _ => return Err(MutationError::Unsupported),
    })
}
fn scalar(value: &dto::ScalarValue, kind: &str) -> Result<ScalarValue, MutationError> {
    let (observed, result) = match value {
        dto::ScalarValue::Text { value } => ("text", ScalarValue::Text(value.clone())),
        dto::ScalarValue::MultilineText { value } => {
            ("multiline_text", ScalarValue::MultilineText(value.clone()))
        }
        dto::ScalarValue::Integer { value } => ("integer", ScalarValue::Integer(value.0.clone())),
        dto::ScalarValue::Real { value } => ("real", ScalarValue::Real(value.0.clone())),
        dto::ScalarValue::Boolean { value } => ("boolean", ScalarValue::Boolean(*value)),
        dto::ScalarValue::Date { value } => ("date", ScalarValue::Date(value.clone())),
        dto::ScalarValue::Timestamp { value } => {
            ("timestamp", ScalarValue::Timestamp(value.0.clone()))
        }
        dto::ScalarValue::Hyperlink { value } => {
            ("hyperlink", ScalarValue::Hyperlink(value.clone()))
        }
        dto::ScalarValue::Xml { value } => ("xml", ScalarValue::Xml(value.clone())),
        dto::ScalarValue::Json { value } => ("json", ScalarValue::Json(value.0.clone())),
        dto::ScalarValue::Vocabulary { value } => (
            "vocabulary",
            ScalarValue::Vocabulary {
                vocabulary_code: value.vocabulary_code.clone(),
                term_code: value.term_code.clone(),
            },
        ),
        dto::ScalarValue::Object { value } => {
            if value.kind != dto::EntityKind::Objects {
                return Err(MutationError::Invalid);
            }
            ("object", ScalarValue::Object(value.id.0.clone()))
        }
    };
    if kind != observed {
        return Err(MutationError::Invalid);
    }
    Ok(result)
}
pub fn property(
    value: &dto::PropertyValue,
    datatype: &str,
    multivalued: bool,
) -> Result<PropertyValue, MutationError> {
    value.to_json().map_err(|_| MutationError::Invalid)?;
    let kind = native_kind(datatype)?;
    let multiplicity = if datatype.starts_with("ARRAY_") {
        if multivalued {
            return Err(MutationError::Unsupported);
        }
        Multiplicity::OrderedArray
    } else if multivalued {
        if !matches!(datatype, "SAMPLE" | "CONTROLLEDVOCABULARY") {
            return Err(MutationError::Unsupported);
        }
        Multiplicity::UnorderedSet
    } else {
        Multiplicity::Single
    };
    let values = match (value, multiplicity) {
        (dto::PropertyValue::Variant1(value), Multiplicity::Single) => vec![scalar(value, kind)?],
        (
            dto::PropertyValue::Variant2(array),
            Multiplicity::OrderedArray | Multiplicity::UnorderedSet,
        ) => {
            if serde_json::to_value(&array.element_kind).map_err(|_| MutationError::Invalid)?
                != kind
            {
                return Err(MutationError::Invalid);
            }
            array
                .values
                .iter()
                .map(|value| match value {
                    Nullable::Value(value) => scalar(value, kind),
                    Nullable::Null if multiplicity == Multiplicity::OrderedArray => {
                        Ok(ScalarValue::Null)
                    }
                    Nullable::Null => Err(MutationError::Invalid),
                })
                .collect::<Result<Vec<_>, _>>()?
        }
        _ => return Err(MutationError::Invalid),
    };
    Ok(PropertyValue {
        native_datatype: datatype.into(),
        multiplicity,
        values,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn public_values_follow_native_multiplicity_and_preserve_precision() {
        let input =
            |value: serde_json::Value| dto::PropertyValue::from_json(&value.to_string()).unwrap();
        let integer = input(json!({"kind":"integer","value":"9007199254740993"}));
        assert_eq!(
            property(&integer, "INTEGER", false).unwrap().values,
            vec![ScalarValue::Integer("9007199254740993".into())]
        );
        assert_eq!(
            property(&integer, "REAL", false).unwrap_err(),
            MutationError::Invalid
        );
        let values = input(
            json!({"kind":"array","element_kind":"integer","values":[null,{"kind":"integer","value":"9007199254740993"}]}),
        );
        let native = property(&values, "ARRAY_INTEGER", false).unwrap();
        assert_eq!(native.multiplicity, Multiplicity::OrderedArray);
        assert_eq!(native.values[0], ScalarValue::Null);
        assert_eq!(
            property(&values, "INTEGER", false).unwrap_err(),
            MutationError::Invalid
        );
        let refs = input(
            json!({"kind":"array","element_kind":"object","values":[{"kind":"object","value":{"kind":"objects","id":"native-id"}}]}),
        );
        assert_eq!(
            property(&refs, "SAMPLE", true).unwrap().multiplicity,
            Multiplicity::UnorderedSet
        );
        let refs_null = input(json!({"kind":"array","element_kind":"object","values":[null]}));
        assert_eq!(
            property(&refs_null, "SAMPLE", true).unwrap_err(),
            MutationError::Invalid
        );
        let json = input(json!({"kind":"json","value":"{\"x\":9007199254740993, \"empty\":null}"}));
        assert_eq!(
            property(&json, "JSON", false).unwrap().values,
            vec![ScalarValue::Json(
                "{\"x\":9007199254740993, \"empty\":null}".into()
            )]
        );
        let invalid = input(json!({"kind":"object","value":{"kind":"datasets","id":"wrong-kind"}}));
        assert_eq!(
            property(&invalid, "SAMPLE", false).unwrap_err(),
            MutationError::Invalid
        );
    }
}
