//! Text-backed editing preserves decimal precision, offsets and JSON source text.
use super::model::Field;
use openmis_contracts::{
    Wire, dto,
    values::{Nullable, Presence},
};
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InputMode {
    #[default]
    Unchanged,
    Unset,
    Value,
}
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ItemInput {
    pub is_null: bool,
    pub text: String,
    /// Preserve the distinct public text variants when editing existing records.
    pub wire_kind: String,
}
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Input {
    pub mode: InputMode,
    pub text: String,
    pub items: Vec<ItemInput>,
    pub wire_kind: String,
}
pub(super) fn datatype(name: &str, multiple: bool) -> Result<(&'static str, bool), &'static str> {
    let (name, array) = match name.strip_prefix("ARRAY_") {
        Some(name) => (name, true),
        None => (name, multiple),
    };
    let kind = match name {
        "VARCHAR" | "STRING" => "text",
        "MULTILINE_VARCHAR" => "multiline_text",
        "INTEGER" => "integer",
        "REAL" => "real",
        "BOOLEAN" => "boolean",
        "DATE" => "date",
        "TIMESTAMP" => "timestamp",
        "HYPERLINK" => "hyperlink",
        "XML" => "xml",
        "JSON" => "json",
        "CONTROLLEDVOCABULARY" => "vocabulary",
        "SAMPLE" | "OBJECT" => "object",
        _ => return Err("This field's datatype is not supported by this client."),
    };
    Ok((kind, array))
}
fn accepts(field: &Field, kind: &str) -> bool {
    kind == field.scalar_kind
        || matches!(field.scalar_kind, "text" | "multiline_text")
            && matches!(kind, "text" | "multiline_text")
}
fn scalar(field: &Field, text: &str, kind: &str) -> Result<Value, &'static str> {
    let kind = if kind.is_empty() {
        field.scalar_kind
    } else {
        kind
    };
    if !accepts(field, kind) {
        return Err("The value does not match the field's datatype.");
    }
    if matches!(kind, "vocabulary" | "object") && text.is_empty() {
        return Err("Choose a value from the available choices.");
    }
    let value = match kind {
        "boolean" => match text {
            "true" => json!(true),
            "false" => json!(false),
            _ => return Err("Choose true or false."),
        },
        "vocabulary" => {
            json!({"vocabulary_code":field.vocabulary.as_ref().ok_or("The vocabulary is unavailable.")?,"term_code":text})
        }
        "object" => json!({"kind":"objects","id":text}),
        _ => json!(text),
    };
    Ok(json!({"kind":kind,"value":value}))
}
fn display(field: &Field, value: &Value) -> Result<ItemInput, &'static str> {
    let kind = value["kind"]
        .as_str()
        .ok_or("The stored field kind is invalid.")?;
    if !accepts(field, kind) {
        return Err("The stored value differs from its declared datatype.");
    }
    let v = &value["value"];
    let text = match kind {
        "boolean" => v
            .as_bool()
            .ok_or("The stored Boolean is invalid.")?
            .to_string(),
        "vocabulary" => {
            if v["vocabulary_code"].as_str() != field.vocabulary.as_deref() {
                return Err("The stored value belongs to a different vocabulary.");
            }
            v["term_code"]
                .as_str()
                .ok_or("The vocabulary value is invalid.")?
                .to_owned()
        }
        "object" => {
            if v["kind"] != "objects" {
                return Err("The stored reference has an unsupported kind.");
            }
            v["id"]
                .as_str()
                .ok_or("The stored reference is invalid.")?
                .to_owned()
        }
        _ => v
            .as_str()
            .ok_or("The stored value is not a lossless string.")?
            .to_owned(),
    };
    Ok(ItemInput {
        is_null: false,
        text,
        wire_kind: kind.into(),
    })
}
pub(super) fn format(
    field: &Field,
    value: &Presence<Nullable<dto::PropertyValue>>,
) -> Result<Input, &'static str> {
    let value = match value {
        Presence::Missing => return Ok(Input::default()),
        Presence::Present(Nullable::Null) => {
            return Ok(Input {
                mode: InputMode::Unset,
                ..Input::default()
            });
        }
        Presence::Present(Nullable::Value(value)) => value,
    };
    let encoded = value
        .to_json()
        .map_err(|_| "The stored value does not match the public contract.")?;
    let value: Value =
        serde_json::from_str(&encoded).map_err(|_| "The stored value cannot be read.")?;
    if field.array {
        let kind = value["element_kind"]
            .as_str()
            .ok_or("The stored array kind is unavailable.")?;
        if value["kind"] != "array" || !accepts(field, kind) {
            return Err("The stored value is not the expected array.");
        }
        let items = value["values"]
            .as_array()
            .ok_or("The stored array is invalid.")?
            .iter()
            .map(|v| {
                if v.is_null() {
                    Ok(ItemInput {
                        is_null: true,
                        ..ItemInput::default()
                    })
                } else {
                    display(field, v)
                }
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Input {
            mode: InputMode::Value,
            items,
            wire_kind: kind.into(),
            text: String::new(),
        })
    } else {
        let item = display(field, &value)?;
        Ok(Input {
            mode: InputMode::Value,
            text: item.text,
            wire_kind: item.wire_kind,
            items: vec![],
        })
    }
}
pub(super) fn parse(
    field: &Field,
    input: &Input,
) -> Result<Presence<Nullable<dto::PropertyValue>>, &'static str> {
    match input.mode {
        InputMode::Unchanged => return Ok(Presence::Missing),
        InputMode::Unset => {
            return if field.required {
                Err("This field is required and cannot be unset.")
            } else {
                Ok(Presence::Present(Nullable::Null))
            };
        }
        InputMode::Value => {}
    }
    let value = if field.array {
        let kind = if input.wire_kind.is_empty() {
            field.scalar_kind
        } else {
            &input.wire_kind
        };
        if !accepts(field, kind) {
            return Err("The array kind does not match this field.");
        }
        let values = input
            .items
            .iter()
            .map(|item| {
                if item.is_null {
                    Ok(Value::Null)
                } else {
                    scalar(
                        field,
                        &item.text,
                        if item.wire_kind.is_empty() {
                            kind
                        } else {
                            &item.wire_kind
                        },
                    )
                }
            })
            .collect::<Result<Vec<_>, _>>()?;
        json!({"kind":"array","element_kind":kind,"values":values})
    } else {
        scalar(field, &input.text, &input.wire_kind)?
    };
    let value = dto::PropertyValue::from_json(&value.to_string())
        .map_err(|_| "Enter a value in the declared format. The existing input has been kept.")?;
    Ok(Presence::Present(Nullable::Value(value)))
}
