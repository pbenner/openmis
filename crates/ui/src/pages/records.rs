//! Search view state is retained in bounded application URLs across record navigation.
mod filter;
mod results;
use crate::{
    app::Context, browser, components::load::Load, records, search::View, state::ReadySession,
    transport::UiError,
};
use leptos::prelude::*;
use openmis_contracts::{Wire, dto};
#[component]
pub fn Records(ready: ReadySession) -> impl IntoView {
    let context = use_context::<Context>().expect("application context");
    let generation = context.generation();
    let saved = browser::window()
        .ok()
        .and_then(|w| w.location().search().ok())
        .unwrap_or_default();
    let restored = View::from_query(&saved);
    let error = RwSignal::new(restored.as_ref().err().map(|e| (*e).to_owned()));
    let initial = restored.unwrap_or_default();
    let draft = RwSignal::new(initial.clone());
    let applied = RwSignal::new(initial);
    let refresh = RwSignal::new(0_u64);
    let load = Load::<dto::EntityPage>::new();
    let result_load = load.clone();
    let loading = context.clone();
    Effect::new(move || {
        let view = applied.get();
        let _ = refresh.get();
        let client = loading.client.clone();
        let request = view.request();
        let path = view.url();
        if let Err(message) = &path {
            error.set(Some((*message).into()));
            return;
        }
        if let Ok(path) = path {
            let _ = browser::replace_path(&path);
        }
        load.fetch(loading.clone(), generation, async move {
            client
                .search_entities(&request.map_err(|_| UiError::Protocol)?)
                .await
        });
    });
    let apply = Callback::new(move |_| {
        let mut next = draft.get_untracked();
        next.restart();
        match next.request().and_then(|_| next.url()) {
            Ok(_) => {
                error.set(None);
                draft.set(next.clone());
                applied.set(next);
                refresh.update(|n| *n += 1);
            }
            Err(message) => {
                error.set(Some(message.into()));
                leptos::task::spawn_local(async {
                    if browser::delay(0).await.is_ok() {
                        let _ = browser::focus("search-errors");
                    }
                });
            }
        }
    });
    let dirty = Signal::derive(move || draft.get() != applied.get());
    let next = Callback::new(move |cursor: String| {
        let mut next = applied.get_untracked();
        next.cursor = Some(cursor);
        next.selected = None;
        draft.set(next.clone());
        applied.set(next);
    });
    let add = Callback::new(move |filter| {
        if draft.with_untracked(|v| v.filters.len()) < 8 {
            draft.update(|v| {
                v.filters.push(filter);
                v.restart();
            });
            error.set(None);
        } else {
            error.set(Some(
                "Use at most eight metadata filters in one view.".into(),
            ));
        }
    });
    view! {<div class="page-heading"><p class="eyebrow">"RESEARCH"</p><h1>"Find research records"</h1><p>"Search the records you can access and compare their type, location and identifier."</p><a href="/workspace">"Browse or create a workspace"</a></div>
        <div id="search-errors" tabindex="-1" role="alert" class="error">{move||error.get()}</div>
        <form class="panel" on:submit=move|e|{e.prevent_default();apply.run(());}>
            <label for="search-kind">"Record kind"</label><select id="search-kind" prop:value=move||draft.with(|v|v.kind.clone()) on:change=move|e|draft.update(|v|v.kind=event_target_value(&e))><option value="all">"All record kinds"</option>{kinds().into_iter().map(|k|view!{<option value=crate::transport::records::entity_kind(&k)>{records::label(&k)}</option>}).collect_view()}</select>
            <label for="search-text">"Identifier, code or name"</label><input id="search-text" type="search" maxlength="512" prop:value=move||draft.with(|v|v.query.clone()) on:input=move|e|draft.update(|v|v.query=event_target_value(&e))/>
            <label for="search-type">"Entity type code"</label><input id="search-type" maxlength="512" prop:value=move||draft.with(|v|v.type_code.clone()) on:input=move|e|draft.update(|v|v.type_code=event_target_value(&e))/>
            <label for="search-location">"Location"</label><input id="search-location" maxlength="512" aria-describedby="search-location-help" prop:value=move||draft.with(|v|v.location.clone()) on:input=move|e|draft.update(|v|v.location=event_target_value(&e))/><p id="search-location-help" class="muted">"Use the canonical location identifier from your workspace."</p>
            <label for="search-sort">"Sort results by"</label><select id="search-sort" prop:value=move||draft.with(|v|v.sort_field.clone()) on:change=move|e|draft.update(|v|v.sort_field=event_target_value(&e))>{[("code","Code"),("name","Name"),("id","Identifier"),("type_code","Type"),("location","Location")].into_iter().map(|(value,label)|view!{<option value=value>{label}</option>}).collect_view()}</select><label class="check-label"><input type="checkbox" prop:checked=move||draft.with(|v|v.descending) on:change=move|e|draft.update(|v|v.descending=event_target_checked(&e))/>"Descending order"</label>
            <FilterList view=draft/>
            <div class="toolbar"><button type="submit">"Search records"</button><button type="button" class="secondary" on:click=move|_|{draft.set(View::default());apply.run(());}>"Clear search"</button><button type="button" class="quiet" disabled=move||applied.with(|v|v.cursor.is_none()) on:click=move|_|apply.run(())>"First results"</button></div><p role="status">{move||dirty.get().then_some("Filters changed. Choose Search records to apply this view.")}</p>
        </form>
        {ready.supports("get_property_definition").then(||view!{<filter::MetadataFilter context=context.clone() generation=generation added=add/>})}
        <Direct view=applied/>
        <results::Results load=result_load view=applied dirty=dirty next=next retry=Callback::new(move|_|refresh.update(|n|*n+=1)) restart=apply/>
    }
}
fn kinds() -> [dto::EntityKind; 5] {
    [
        dto::EntityKind::Spaces,
        dto::EntityKind::Projects,
        dto::EntityKind::Collections,
        dto::EntityKind::Objects,
        dto::EntityKind::Datasets,
    ]
}
#[component]
fn FilterList(view: RwSignal<View>) -> impl IntoView {
    view! {<ul class="search-filters">{move||view.with(|v|v.filters.iter().enumerate().map(|(index,filter)|{
        let description=crate::search::filter_label(filter);
        view!{<li><span>{description}</span><button type="button" class="quiet" on:click=move|_|view.update(|v|{if index<v.filters.len(){v.filters.remove(index);v.restart();}})>{format!("Remove filter {}",index+1)}</button></li>}
    }).collect_view())}</ul>}
}
#[component]
fn Direct(view: RwSignal<View>) -> impl IntoView {
    let id = RwSignal::new(String::new());
    let kind = RwSignal::new("objects".to_owned());
    let error = RwSignal::new(None::<String>);
    view! {<details class="panel"><summary>"Open a record by identifier"</summary><p>"This lookup works independently of the search index."</p><form on:submit=move|e|{e.prevent_default();let target=dto::EntityRef{kind:records::kind(&kind.get_untracked()).expect("selected kind"),id:dto::Id(id.get_untracked())};let result=target.to_json().map_err(|_|"Enter a valid record identifier.").and_then(|_|view.with_untracked(|v|v.record_link(&target)));match result{Ok(link)=>{if browser::window().and_then(|w|w.location().set_href(&link).map_err(|_|UiError::Configuration)).is_err(){error.set(Some("The record address could not be opened.".into()));}},Err(e)=>error.set(Some(e.into()))}}><label for="direct-kind">"Record kind to open"</label><select id="direct-kind" prop:value=move||kind.get() on:change=move|e|kind.set(event_target_value(&e))>{kinds().into_iter().map(|k|view!{<option value=crate::transport::records::entity_kind(&k)>{records::label(&k)}</option>}).collect_view()}</select><label for="direct-id">"Exact record identifier"</label><input id="direct-id" maxlength="512" prop:value=move||id.get() on:input=move|e|id.set(event_target_value(&e))/><button>"Open record"</button><p class="error" role="alert">{move||error.get()}</p></form></details>}
}
