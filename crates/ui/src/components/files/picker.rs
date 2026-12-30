use crate::{
    app::Context,
    components::load::Load,
    files::Destination,
    records,
    transport::{files::FileListing, records::EntityQuery},
};
use leptos::prelude::*;
use openmis_contracts::{dto, values::Nullable};
#[component]
pub(super) fn DirectoryPicker(
    destination: RwSignal<Destination>,
    context: Context,
    generation: u64,
    disabled: Signal<bool>,
    allow_owner_change: bool,
) -> impl IntoView {
    let kind = RwSignal::new(destination.with_untracked(|d| d.owner.kind.clone()));
    let owner_cursor = RwSignal::new(None::<String>);
    let folder_cursor = RwSignal::new(None::<String>);
    let owners = Load::<dto::EntityPage>::new();
    let owner_data = owners.data;
    if allow_owner_change {
        let context = context.clone();
        Effect::new(move || {
            let kind = kind.get();
            let cursor = owner_cursor.get();
            let client = context.client.clone();
            owners.fetch(context.clone(), generation, async move {
                client
                    .list_entities(
                        &kind,
                        EntityQuery {
                            cursor: cursor.as_deref(),
                            ..Default::default()
                        },
                    )
                    .await
            });
        });
    }
    let load = Load::<FileListing>::new();
    let data = load.data;
    Effect::new(move || {
        let selected = destination.get();
        let cursor = folder_cursor.get();
        let client = context.client.clone();
        load.fetch(context.clone(), generation, async move {
            let parent = selected.parent();
            client
                .list_entity_files(
                    &selected.owner,
                    match &parent {
                        Nullable::Value(id) => Some(id.0.as_str()),
                        Nullable::Null => None,
                    },
                    false,
                    cursor.as_deref(),
                )
                .await
        });
    });
    view! {<fieldset class="file-destination" disabled=move||disabled.get()><legend>"Destination"</legend>
        <p>{move||destination.with(|d|format!("Selected record: {} · {}",records::label(&d.owner.kind),d.owner.id.0))}</p>
        {allow_owner_change.then(||view! {
            <label for="file-destination-kind">"Browse destination records"</label><select id="file-destination-kind" prop:value=move||crate::transport::records::entity_kind(&kind.get()) on:change=move|e|{if let Some(value)=records::kind(&event_target_value(&e)){kind.set(value);owner_cursor.set(None);}}><option value="objects">"Objects"</option><option value="collections">"Collections"</option></select>
            {move||match owner_data.get(){
                None=>view!{<p role="status">"Loading accessible destination records…"</p>}.into_any(),
                Some(Err(e))=>view!{<p class="error" role="alert">{e.message().to_owned()}</p>}.into_any(),
                Some(Ok(page))=>{
                    let next=match &page.page.next_cursor{Nullable::Value(c)=>Some(c.clone()),Nullable::Null=>None};
                    view!{<label for="file-destination-owner">"Destination record"</label><select id="file-destination-owner" on:change=move|e|{let id=event_target_value(&e);if let Some(record)=owner_data.get_untracked().and_then(Result::ok).and_then(|p|p.items.iter().find(|r|r.id.0==id&&r.kind==kind.get_untracked()).cloned()){destination.set(Destination{owner:dto::EntityRef{kind:record.kind,id:record.id},directories:vec![]});folder_cursor.set(None);}}><option value="">"Choose an accessible record"</option>{page.items.iter().map(|r|view!{<option value=r.id.0.clone()>{format!("{} · {}",r.code,r.id.0)}</option>}).collect_view()}</select><button type="button" class="quiet" disabled=next.is_none() on:click=move|_|owner_cursor.set(next.clone())>"Next destination records"</button><button type="button" class="quiet" disabled=move||owner_cursor.get().is_none() on:click=move|_|owner_cursor.set(None)>"First destination records"</button>}.into_any()
                }
            }}
        })}
        <p>"Selected folder: "<strong>{move||destination.with(Destination::label)}</strong></p>
        <button type="button" class="secondary" disabled=move||destination.with(|d|d.directories.is_empty()) on:click=move|_|{destination.update(|d|{d.directories.pop();});folder_cursor.set(None);}>"Up a destination folder"</button>
        {move||match data.get(){
            None=>view!{<p role="status">"Loading destination folders…"</p>}.into_any(),
            Some(Err(e))=>view!{<p class="error" role="alert">{e.message().to_owned()}</p>}.into_any(),
            Some(Ok(list))=>{
                let next=match &list.page.page.next_cursor{Nullable::Value(c)=>Some(c.clone()),Nullable::Null=>None};
                view! {<ul>{list.page.items.iter().filter(|f|f.kind==dto::EntityFileKind::Directory&&f.state==dto::EntityFileState::Active).map(|folder|{let id=folder.id.clone();let name=folder.name.clone();view!{<li><button type="button" class="quiet" disabled=move||destination.with(|d|d.directories.len()>=64) on:click=move|_|{destination.update(|d|d.directories.push((id.clone(),name.clone())));folder_cursor.set(None);}>{format!("Choose folder {}",folder.name)}</button></li>}}).collect_view()}</ul><button type="button" class="quiet" disabled=next.is_none() on:click=move|_|folder_cursor.set(next.clone())>"Next destination folders"</button>}.into_any()
            }
        }}
        <p class="muted">"The selected record and folder will be checked again when the operation runs."</p>
    </fieldset>}
}
