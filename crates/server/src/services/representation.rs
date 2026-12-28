//! Lossless presentation of authorized native records. Native validity intervals
//! are explicitly represented as intervals, never invented before/after events.
mod entities;
mod history;
#[cfg(test)]
mod tests;
pub use entities::{entity, storage_metadata};
pub use history::history;
use openmis_contracts::{Wire, dto};
use openmis_domain::entities::values::{Multiplicity, PropertyValue, ScalarValue};
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RepresentationError;
pub(super) fn typed<T: Wire>(value: Value) -> Result<T, RepresentationError> {
    T::from_json(&value.to_string()).map_err(|_| RepresentationError)
}
pub(super) fn timestamp(micros: i64) -> Result<String, RepresentationError> {
    chrono::DateTime::from_timestamp_micros(micros)
        .map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Micros, true))
        .ok_or(RepresentationError)
}
pub(super) fn attribution(
    actor: Option<&str>,
    micros: Option<i64>,
) -> Result<Value, RepresentationError> {
    Ok(json!({"actor_id":actor,"at":micros.map(timestamp).transpose()?}))
}
pub fn scalar(value: &ScalarValue) -> Value {
    use ScalarValue::*;
    let (kind, value) = match value {
        Null => return Value::Null,
        Text(v) => ("text", json!(v)),
        MultilineText(v) => ("multiline_text", json!(v)),
        Integer(v) => ("integer", json!(v)),
        Real(v) => ("real", json!(v)),
        Boolean(v) => ("boolean", json!(v)),
        Date(v) => ("date", json!(v)),
        Timestamp(v) => ("timestamp", json!(v)),
        Hyperlink(v) => ("hyperlink", json!(v)),
        Xml(v) => ("xml", json!(v)),
        Json(v) => ("json", json!(v)),
        Vocabulary {
            vocabulary_code,
            term_code,
        } => (
            "vocabulary",
            json!({"vocabulary_code":vocabulary_code,"term_code":term_code}),
        ),
        Object(id) => ("object", json!({"kind":"objects","id":id})),
    };
    json!({"kind":kind,"value":value})
}
pub fn property(value: &PropertyValue) -> Result<dto::PropertyValue, RepresentationError> {
    let value = match value.multiplicity {
        Multiplicity::Single => {
            if value.values.len() != 1 || value.values[0] == ScalarValue::Null {
                return Err(RepresentationError);
            }
            scalar(&value.values[0])
        }
        Multiplicity::OrderedArray | Multiplicity::UnorderedSet => {
            let element = match value.native_datatype.as_str() {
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
                _ => return Err(RepresentationError),
            };
            json!({"kind":"array","element_kind":element,"values":value.values.iter().map(scalar).collect::<Vec<_>>()})
        }
    };
    typed(value)
}
pub(super) fn properties(
    values: &openmis_domain::entities::values::Properties,
) -> Result<Value, RepresentationError> {
    let values = values
        .iter()
        .map(|(key, value)| {
            serde_json::to_value(property(value)?)
                .map(|v| (key.clone(), v))
                .map_err(|_| RepresentationError)
        })
        .collect::<Result<serde_json::Map<_, _>, _>>()?;
    Ok(Value::Object(values))
}
pub fn relation(
    relation: &openmis_domain::relations::Relation,
) -> Result<dto::Relation, RepresentationError> {
    use openmis_domain::{metadata::definitions::EntityKind, relations::RelationKind};
    let endpoint = |e: &openmis_domain::relations::Endpoint| {
        json!({
            "id":e.id,"kind":match e.kind { EntityKind::Collection=>"collections", EntityKind::Object=>"objects", EntityKind::Dataset=>"datasets" }
        })
    };
    let mut value = json!({"id":relation.id,"revision":relation.revision,
        "kind":match relation.edge.kind { RelationKind::SemanticReference=>"semantic_reference",RelationKind::ParentChild=>"parent_child" },
        "source":endpoint(&relation.edge.source),"target":endpoint(&relation.edge.target)});
    if let Some(code) = &relation.edge.property_code {
        value["property_code"] = json!(code);
    }
    typed(value)
}
