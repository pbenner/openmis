//! Research file panels distinguish immutable registrations and mutable entity content.
mod actions;
mod dataset;
mod detail;
mod editor;
mod mutable;
mod picker;
use crate::{app::Context, state::ReadySession};
use leptos::prelude::*;
use openmis_contracts::dto;

#[component]
pub fn Files(
    record: dto::Entity,
    ready: ReadySession,
    context: Context,
    generation: u64,
) -> impl IntoView {
    let owner = dto::EntityRef {
        kind: record.kind.clone(),
        id: record.id.clone(),
    };
    view! {
        {match record.kind {
            dto::EntityKind::Datasets if ready.supports("list_dataset_files") => view! {<dataset::Dataset id=record.id.0.clone() context=context.clone() generation=generation can_download=ready.supports("download_dataset_file")/>}.into_any(),
            dto::EntityKind::Objects | dto::EntityKind::Collections if ready.supports("list_entity_files") => view! {<mutable::Mutable owner=owner.clone() ready=ready.clone() context=context.clone() generation=generation/>}.into_any(),
            _ => ().into_any(),
        }}
    }
}
pub(super) fn attribution(value: &dto::Attribution) -> String {
    use openmis_contracts::values::Nullable;
    format!(
        "{} · {}",
        match &value.actor_id {
            Nullable::Value(id) => id.0.as_str(),
            Nullable::Null => "Actor not recorded",
        },
        match &value.at {
            Nullable::Value(time) => time.0.as_str(),
            Nullable::Null => "Time not recorded",
        }
    )
}
