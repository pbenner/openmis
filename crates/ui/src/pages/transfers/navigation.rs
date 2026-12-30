//! Restart follows an explicit new intent and freshly observed replacement revision.
use crate::{app::Context, components::load::Load, records, transfers};
use leptos::prelude::*;
use openmis_contracts::{dto, values::Nullable};
#[component]
pub(super) fn Navigation(
    target: dto::TransferTarget,
    restart: bool,
    context: Context,
    generation: u64,
) -> impl IntoView {
    match target {
        dto::TransferTarget::EntityFiles { owner, parent_id } => {
            let new = transfers::new_link(
                &owner,
                match &parent_id {
                    Nullable::Value(id) => Some(id.0.as_str()),
                    Nullable::Null => None,
                },
                false,
            );
            view! {<div class="toolbar"><a href=records::link(&owner.kind,&owner.id.0)>"Open owner record"</a>{restart.then(||view!{<a class="button secondary" href=new>"Start a new transfer"</a>})}</div>}.into_any()
        }
        dto::TransferTarget::DatasetRegistration { owner, .. } => {
            let new = transfers::new_link(&owner, None, true);
            view! {<div class="toolbar"><a href=records::link(&owner.kind,&owner.id.0)>"Open owner record"</a>{restart.then(||view!{<a class="button secondary" href=new>"Start a new transfer"</a>})}</div>}.into_any()
        }
        dto::TransferTarget::EntityFileReplacement { file_id, .. } => {
            let load = Load::<dto::EntityFile>::new();
            let data = load.data;
            let client = context.client.clone();
            load.fetch(context, generation, async move {
                client.get_entity_file(&file_id.0).await
            });
            view! {{move||match data.get(){None=>view!{<p role="status">"Loading current file location…"</p>}.into_any(),Some(Err(e))=>view!{<p role="alert">{e.message().to_owned()}</p>}.into_any(),Some(Ok(file))=>view!{<div class="toolbar"><a href=records::link(&file.owner.kind,&file.owner.id.0)>"Open owner record"</a>{(restart&&file.state==dto::EntityFileState::Active).then(||view!{<a class="button secondary" href=transfers::replacement_link(&file)>"Start a new transfer"</a>})}</div>}.into_any()}}}.into_any()
        }
    }
}
