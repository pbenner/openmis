//! Native intervals remain intervals; missing authors and values are not invented.
use openmis_contracts::{dto, values::Presence};
use serde_json::Value;

pub struct Details {
    pub label: String,
    pub interval: Option<(String, Option<String>)>,
    pub values: Vec<(String, String)>,
}
pub fn details(entry: &dto::HistoryEntry) -> Result<Option<Details>, &'static str> {
    let Presence::Present(metadata) = &entry.native_metadata else {
        return Ok(None);
    };
    let metadata: Value = serde_json::from_str(&metadata.0)
        .map_err(|_| "Native history details could not be read.")?;
    if metadata["representation"] != "validity_interval" {
        return Ok(None);
    }
    let from = metadata["valid_from"]
        .as_str()
        .ok_or("The history interval has no start time.")?
        .to_owned();
    let until = match metadata.get("valid_until") {
        Some(Value::String(value)) => Some(value.clone()),
        Some(Value::Null) => None,
        _ => return Err("The history interval has no valid end marker."),
    };
    let state = metadata["state"]
        .as_object()
        .ok_or("The recorded history state is unavailable.")?;
    let mut values = Vec::new();
    let mut field = |key: &str, label: &str| {
        if let Some(value) = state.get(key) {
            values.push((label.into(), display(value)));
        }
    };
    let label = match entry.action.as_str() {
        "native_property_interval" => {
            field("code", "Property");
            field("datatype", "Data type");
            let value = state
                .get("value")
                .ok_or("The stored property value is unavailable.")?;
            values.push((
                "Stored value".into(),
                match value["kind"].as_str() {
                    Some("redacted_reference") => "Reference unavailable".into(),
                    Some("absent") => "Absent".into(),
                    Some("native_array") => stored(value, "values")?,
                    Some("object") => stored(value, "id")?,
                    Some("native_text" | "vocabulary_label" | "json") => stored(value, "value")?,
                    _ => return Err("This native property representation is unsupported."),
                },
            ));
            "Native property interval"
        }
        "native_relationship_interval" => {
            field("relation", "Relationship");
            if state.get("redacted") == Some(&Value::Bool(true)) {
                values.push(("Related record".into(), "Unavailable".into()));
            } else {
                field("related_id", "Related record");
                field("ordinal", "Position");
                field("annotations_json", "Annotations");
            }
            "Native relationship interval"
        }
        "native_content_copy_interval" => {
            for (key, label) in [
                ("external_code", "External code"),
                ("path", "Path"),
                ("git_commit_hash", "Git commit"),
                ("external_management_label", "External system"),
            ] {
                field(key, label);
            }
            "Native content-copy interval"
        }
        _ => return Err("This native history representation is unsupported."),
    };
    Ok(Some(Details {
        label: label.into(),
        interval: Some((from, until)),
        values,
    }))
}
fn stored(value: &Value, key: &str) -> Result<String, &'static str> {
    value
        .get(key)
        .map(display)
        .ok_or("The stored property value is unavailable.")
}
fn display(value: &Value) -> String {
    match value {
        Value::Null => "null".into(),
        Value::String(value) if value.is_empty() => "\"\" (empty text)".into(),
        Value::String(value) => value.clone(),
        _ => serde_json::to_string_pretty(value).unwrap_or_else(|_| "Unavailable".into()),
    }
}
