//! The current record and originating search are kept as typed application context.
use crate::{records, search::Navigation};
use leptos::prelude::*;
use openmis_contracts::dto;
#[derive(Clone)]
pub struct RecordLinks {
    pub navigation: Navigation,
    pub source: dto::EntityRef,
}
pub fn record_link(kind: &dto::EntityKind, id: &str) -> Result<String, &'static str> {
    let target = dto::EntityRef {
        kind: kind.clone(),
        id: dto::Id(id.into()),
    };
    match use_context::<RecordLinks>() {
        Some(links) => links.navigation.link(&target, &links.source),
        None => Ok(records::link(kind, id)),
    }
}

#[component]
pub fn RecordLink(kind: dto::EntityKind, id: String, label: String) -> impl IntoView {
    match record_link(&kind, &id) {
        Ok(href) => view! {<a href=href>{label}</a>}.into_any(),
        Err(message) => {
            view! {<span>{label}<span class="error">{format!(" · {message}")}</span></span>}
                .into_any()
        }
    }
}
