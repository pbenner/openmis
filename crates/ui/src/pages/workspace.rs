use crate::{
    app::Context, components::load::Load, records, state::ReadySession,
    transport::records::EntityQuery,
};
use leptos::prelude::*;
use openmis_contracts::{dto, values::Nullable};
mod create;
mod placement;
pub use placement::PlacementPicker;

#[component]
pub fn Workspace(ready: ReadySession) -> impl IntoView {
    let context = use_context::<Context>().expect("application context");
    let generation = context.generation();
    let kind = RwSignal::new(dto::EntityKind::Spaces);
    let cursor = RwSignal::new(None::<String>);
    let filter = RwSignal::new(String::new());
    let refresh = RwSignal::new(0_u64);
    let load = Load::<dto::EntityPage>::new();
    let data = load.data;
    let loading = context.clone();
    Effect::new(move || {
        let kind = kind.get();
        let cursor = cursor.get();
        let _ = refresh.get();
        let client = loading.client.clone();
        load.fetch(loading.clone(), generation, async move {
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
    let create_enabled = ready.supports("create_entity")
        && ready.capabilities.write_mode == dto::CapabilitiesWriteMode::Enabled;
    view! {<div class="page-heading"><p class="eyebrow">"RESEARCH"</p><h1>"Workspace"</h1><p>"Browse the records you can access, choose a destination, or create a workspace."</p></div>
        <section class="panel"><label for="workspace-page-filter">"Filter records on this page"</label><input id="workspace-page-filter" type="search" prop:value=move||filter.get() on:input=move|e|filter.set(event_target_value(&e))/><label for="workspace-kind">"Record kind"</label><select id="workspace-kind" prop:value=move||crate::transport::records::entity_kind(&kind.get()) on:change=move|e|{if let Some(value)=records::kind(&event_target_value(&e)){kind.set(value);cursor.set(None);}}>{[dto::EntityKind::Spaces,dto::EntityKind::Projects,dto::EntityKind::Collections,dto::EntityKind::Objects,dto::EntityKind::Datasets].into_iter().map(|k|view!{<option value=crate::transport::records::entity_kind(&k)>{records::label(&k)}</option>}).collect_view()}</select>
            <div class="toolbar"><button class="secondary" on:click=move|_|{cursor.set(None);refresh.update(|n|*n+=1);}>"Refresh records"</button><button class="quiet" disabled=move||cursor.get().is_none() on:click=move|_|cursor.set(None)>"First page"</button></div>
        </section>
        {move||match data.get(){None=>view!{<p role="status">"Loading accessible records…"</p>}.into_any(),Some(Err(e))=>view!{<p class="error" role="alert">{e.message().to_owned()}</p>}.into_any(),Some(Ok(page))=>{
            let next=match &page.page.next_cursor{Nullable::Value(c)=>Some(c.clone()),Nullable::Null=>None};
            let needle=filter.get().to_lowercase();let items=page.items.iter().filter(|r|r.code.to_lowercase().contains(&needle)||r.id.0.to_lowercase().contains(&needle)).collect::<Vec<_>>();
            view!{<section class="catalog-list" aria-label="Accessible records">{items.is_empty().then(||view!{<div class="panel empty-state"><h2>{if page.items.is_empty(){"No accessible records on this page"}else{"No records match this page filter"}}</h2><p>"Clear the filter, choose another record kind, create a workspace below, or ask your project administrator for access."</p></div>})}
                {items.into_iter().map(|record|view!{<article class="panel"><h2><a href=records::link(&record.kind,&record.id.0)>{record.code.clone()}</a></h2><p class="record-id">{record.id.0.clone()}</p><p>{record.lifecycle.clone()}</p></article>}).collect_view()}
            </section><div class="pagination"><button class="secondary" disabled=next.is_none() on:click=move|_|cursor.set(next.clone())>"Next records"</button></div>}.into_any()
        }}}
        {create_enabled.then(||view!{<section class="panel"><h2>"Create a research record"</h2><div class="toolbar">{[dto::EntityKind::Collections,dto::EntityKind::Objects,dto::EntityKind::Datasets].into_iter().map(|kind|view!{<a class="button" href=records::new_link(&kind)>{format!("New {}",records::label(&kind).to_lowercase().trim_end_matches('s'))}</a>}).collect_view()}</div></section>})}
        {create_enabled.then(||view!{<create::CreateWorkspace context=context generation=generation refreshed=Callback::new(move|_|refresh.update(|n|*n+=1))/>})}
        {(!create_enabled).then(||view!{<p class="notice">"Workspace creation is unavailable. Ask your project administrator about access and write availability."</p>})}
    }
}
