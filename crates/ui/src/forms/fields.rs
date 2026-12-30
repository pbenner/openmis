//! Accessible controls share the lossless edit representation with both clients.
use super::model::Field;
#[cfg(target_arch = "wasm32")]
mod widgets;
#[cfg(target_arch = "wasm32")]
pub use widgets::FieldControl;
#[cfg(target_arch = "wasm32")]
mod choices;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlKind {
    Text,
    Multiline,
    Boolean,
    Choice,
}
pub fn control_kind(field: &Field) -> ControlKind {
    match field.scalar_kind {
        "boolean" => ControlKind::Boolean,
        "object" | "vocabulary" => ControlKind::Choice,
        "json" | "xml" | "multiline_text" => ControlKind::Multiline,
        _ if field.datatype == "MULTILINE_VARCHAR" => ControlKind::Multiline,
        _ => ControlKind::Text,
    }
}
pub fn format_help(field: &Field) -> &'static str {
    match field.scalar_kind {
        "integer" => "Enter a whole number using digits and an optional minus sign.",
        "real" => "Use a decimal point. Values are retained exactly as entered.",
        "date" => "Use YYYY-MM-DD, for example 2024-02-29.",
        "timestamp" => "Include the time zone, for example 2026-12-29T10:11:12.123456+01:00.",
        "json" => "Enter valid JSON. Number precision and formatting are retained.",
        "object" => "Choose an accessible record of the declared type.",
        "vocabulary" => "Choose a term from the declared controlled vocabulary.",
        _ => "",
    }
}
/// Stable, unambiguous DOM ids; property codes remain text, never markup or selectors.
pub fn field_id(code: &str) -> String {
    format!(
        "record-property-{}",
        percent_encoding::utf8_percent_encode(code, percent_encoding::NON_ALPHANUMERIC)
    )
}

/// The core listing API is paged; indexed search is a separate capability.
/// Filter only authorized records returned by that API, or resolve an exact id.
pub async fn reference_choices(
    client: &crate::transport::Client,
    type_code: Option<&str>,
    id: Option<&str>,
    cursor: Option<&str>,
) -> Result<openmis_contracts::dto::EntityPage, crate::transport::UiError> {
    use crate::transport::{UiError, records::EntityQuery};
    use openmis_contracts::{
        dto,
        values::{Nullable, Presence},
    };
    let mut page = match id {
        Some(id) => {
            let entity = client.get_entity(&dto::EntityKind::Objects, id).await?;
            if entity.id.0 != id {
                return Err(UiError::Protocol);
            }
            dto::EntityPage {
                items: vec![entity],
                page: dto::PageInfo {
                    next_cursor: Nullable::Null,
                    has_more: false,
                    index_status: Presence::Missing,
                    index_generation: Presence::Missing,
                },
            }
        }
        None => {
            client
                .list_entities(
                    &dto::EntityKind::Objects,
                    EntityQuery {
                        cursor,
                        ..Default::default()
                    },
                )
                .await?
        }
    };
    if page
        .items
        .iter()
        .any(|e| e.kind != dto::EntityKind::Objects)
    {
        return Err(UiError::Protocol);
    }
    page.items.retain(|e| {
        type_code.is_none_or(
            |code| matches!(&e.type_code,Presence::Present(Nullable::Value(value)) if value==code),
        )
    });
    Ok(page)
}
