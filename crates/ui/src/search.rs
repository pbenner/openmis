//! Public search presentation state. URLs retain a view, never grant record access.
mod display;
mod navigation;
use crate::{records, transport::UiError};
pub use display::{filter_label, property_label};
pub use navigation::Navigation;
use openmis_contracts::{Wire, dto, values::Presence};
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct View {
    pub kind: String,
    pub query: String,
    pub type_code: String,
    pub location: String,
    pub filters: Vec<dto::FilterExpression>,
    pub sort_field: String,
    pub descending: bool,
    pub cursor: Option<String>,
    pub selected: Option<dto::EntityRef>,
}
impl Default for View {
    fn default() -> Self {
        Self {
            kind: "objects".into(),
            query: String::new(),
            type_code: String::new(),
            location: String::new(),
            filters: vec![],
            sort_field: "code".into(),
            descending: false,
            cursor: None,
            selected: None,
        }
    }
}
impl View {
    pub fn request(&self) -> Result<dto::SearchRequest, &'static str> {
        if self.query.len() > 512
            || self.type_code.len() > 512
            || self.location.len() > 512
            || self.filters.len() > 8
            || self
                .cursor
                .as_ref()
                .is_some_and(|s| s.is_empty() || s.len() > 512)
        {
            return Err(
                "Narrow this view: search text and identifiers may contain at most 512 bytes and eight additional filters.",
            );
        }
        if self
            .selected
            .as_ref()
            .is_some_and(|s| s.id.0.is_empty() || s.id.0.len() > 512 || s.id.0.contains('\0'))
        {
            return Err("The selected record identifier is invalid.");
        }
        let mut value = json!({"limit":25,"sort":[{"field":self.sort_field,"direction":if self.descending{"desc"}else{"asc"}}]});
        if self.kind != "all" {
            records::kind(&self.kind).ok_or("Choose a supported record kind.")?;
            value["kinds"] = json!([self.kind]);
        }
        if !self.query.is_empty() {
            value["query"] = json!(self.query);
        }
        if let Some(cursor) = &self.cursor {
            value["cursor"] = json!(cursor);
        }
        let mut filters = self.filters.clone();
        for (field, text) in [("type_code", &self.type_code), ("location", &self.location)] {
            if !text.is_empty() {
                filters.push(predicate(
                    field,
                    "eq",
                    Some(
                        dto::PropertyValue::from_json(
                            &json!({"kind":"text","value":text}).to_string(),
                        )
                        .map_err(|_| "The filter text is invalid.")?,
                    ),
                )?);
            }
        }
        if !filters.is_empty() {
            value["filter"] = json!({"kind":"all","filters":filters});
        }
        dto::SearchRequest::from_json(&value.to_string())
            .map_err(|_| "The filter or sort order is invalid. Review the view settings.")
    }
    pub fn url(&self) -> Result<String, &'static str> {
        Navigation {
            results: Some(self.clone()),
            previous: None,
        }
        .url("/records")
    }
    pub fn from_query(query: &str) -> Result<Self, &'static str> {
        let nav = Navigation::from_query(query)?;
        if nav.previous.is_some() {
            return Err("This search address contains a record navigation target.");
        }
        Ok(nav.results.unwrap_or_default())
    }
    pub fn record_link(&self, target: &dto::EntityRef) -> Result<String, &'static str> {
        let mut view = self.clone();
        view.selected = Some(target.clone());
        Navigation {
            results: Some(view),
            previous: None,
        }
        .url(&records::link(&target.kind, &target.id.0))
    }
    pub fn restart(&mut self) {
        self.cursor = None;
        self.selected = None;
    }
}
pub fn predicate(
    field: &str,
    operator: &str,
    value: Option<dto::PropertyValue>,
) -> Result<dto::FilterExpression, &'static str> {
    let mut filter = json!({"kind":"predicate","field":field,"operator":operator});
    if let Some(value) = value {
        filter["value"] = json!(value);
    }
    dto::FilterExpression::from_json(&filter.to_string())
        .map_err(|_| "The field, operator and value do not form a supported filter.")
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Readiness {
    Ready,
    Rebuilding,
    Unavailable,
    Unknown,
}
impl Readiness {
    pub fn from_page(page: &dto::PageInfo) -> Self {
        match page.index_status {
            Presence::Present(dto::PageInfoIndexStatus::Ready) => Self::Ready,
            Presence::Present(dto::PageInfoIndexStatus::Rebuilding) => Self::Rebuilding,
            Presence::Present(dto::PageInfoIndexStatus::Unavailable) => Self::Unavailable,
            Presence::Missing => Self::Unknown,
        }
    }
    pub fn complete(self) -> bool {
        self == Self::Ready
    }
    pub fn message(self) -> &'static str {
        match self {
            Self::Ready => "Search is ready.",
            Self::Rebuilding => {
                "The search index is rebuilding. These results may be incomplete. Try again shortly or open a record by identifier."
            }
            Self::Unavailable => {
                "Search is temporarily unavailable. Try again or open a record by identifier."
            }
            Self::Unknown => {
                "Search completeness has not been reported. Refresh the view or open a record by identifier."
            }
        }
    }
}
pub fn error_message(error: &UiError) -> &str {
    match error.code() {
        "stale_cursor" => {
            "The results changed while you were browsing. Restart from the first page; your filters have been kept."
        }
        "native_read_unavailable" => {
            "Search is temporarily unavailable. Try again or open a record by identifier."
        }
        _ => error.message(),
    }
}
