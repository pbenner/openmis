use crate::{
    components::load::Load,
    records,
    search::{self, Readiness, View},
};
use leptos::prelude::*;
use openmis_contracts::{
    dto,
    values::{Nullable, Presence},
};
#[component]
pub fn Results(
    load: Load<dto::EntityPage>,
    view: RwSignal<View>,
    dirty: Signal<bool>,
    next: Callback<String>,
    retry: Callback<()>,
    restart: Callback<()>,
) -> impl IntoView {
    view! {<section aria-label="Search results" aria-live="polite">{move||match load.data.get(){
        None=>view!{<p role="status">"Searching accessible records…"</p>}.into_any(),
        Some(Err(e))=>view!{<div class="panel"><p class="error" role="alert">{search::error_message(&e).to_owned()}</p><div class="toolbar"><button class="secondary" on:click=move|_|retry.run(())>"Try search again"</button><button class="secondary" on:click=move|_|restart.run(())>"Restart from first page"</button></div></div>}.into_any(),
        Some(Ok(page))=>{
            let readiness=Readiness::from_page(&page.page);let next_cursor=match &page.page.next_cursor{Nullable::Value(c)=>Some(c.clone()),Nullable::Null=>None};
            let complete=readiness.complete();let has_next=next_cursor.is_some();
            view!{<p role="status" class=if complete{"muted"}else{"notice"}>{readiness.message()}</p>
                {(!complete).then(||view!{<button class="secondary" on:click=move|_|restart.run(())>"Check search readiness"</button>})}
                {(complete&&page.items.is_empty()).then(||view!{<div class="panel empty-state"><h2>"No accessible records match this view"</h2><p>"Change the filters or open a record by its identifier."</p></div>})}
                <div class="catalog-list">{page.items.iter().map(|record|{
                    let reference=dto::EntityRef{kind:record.kind.clone(),id:record.id.clone()};
                    let link=view.with(|v|v.record_link(&reference));
                    let error=link.as_ref().err().copied();let href=link.ok();
                    let selected=view.with(|v|v.selected.as_ref()==Some(&reference));
                    view!{<article class="panel search-result" class:selected=selected><p class="eyebrow">{records::label(&record.kind)}</p><h2><a href=href aria-current=selected.then_some("true")>{record.code.clone()}</a></h2>{error.map(|message|view!{<p class="error">{message}</p>})}<dl class="definition-fields"><dt>"Identifier"</dt><dd class="record-id">{record.id.0.clone()}</dd><dt>"Type"</dt><dd>{match &record.type_code{Presence::Present(Nullable::Value(t))=>t.clone(),_=>"Not typed".into()}}</dd><dt>"Location"</dt><dd>{location(record)}</dd><dt>"Lifecycle"</dt><dd>{record.lifecycle.clone()}</dd></dl>{name(record).map(|name|view!{<p>{name}</p>})}</article>}
                }).collect_view()}</div>
                <div class="pagination"><button class="secondary" disabled=move||dirty.get()||!complete||!has_next on:click={let next_cursor=next_cursor.clone();move|_|{if let Some(cursor)=&next_cursor{next.run(cursor.clone());}}}>"Next results"</button></div>
            }.into_any()
        }
    }}</section>}
}
fn location(record: &dto::Entity) -> String {
    match &record.placement {
        Presence::Present(Nullable::Value(p)) => match &p.parent_id {
            Presence::Present(id) => format!("{} · {}", records::placement_label(&p.kind), id.0),
            _ => records::placement_label(&p.kind).into(),
        },
        _ => "No location available".into(),
    }
}
fn name(record: &dto::Entity) -> Option<String> {
    for key in ["NAME", "$NAME"] {
        if let Some(Nullable::Value(dto::PropertyValue::Variant1(dto::ScalarValue::Text {
            value,
        }))) = record.properties.0.get(key)
        {
            return Some(value.clone());
        }
    }
    None
}
