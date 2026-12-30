use crate::{app::Context, processes, state::ReadySession, transport::UiError};
use leptos::{prelude::*, task::spawn_local};
use openmis_contracts::{dto, values::Nullable};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};
mod editor;
mod metadata;
mod save;

#[component]
pub fn Processes(ready: ReadySession) -> impl IntoView {
    let context = use_context::<Context>().expect("application context");
    let generation = context.generation();
    let cursor = RwSignal::new(None::<String>);
    let refresh = RwSignal::new(0_u64);
    let data = RwSignal::new(None::<Result<dto::ProcessPage, UiError>>);
    let serial = Arc::new(AtomicU64::new(0));
    let stopped = serial.clone();
    on_cleanup(move || {
        stopped.fetch_add(1, Ordering::SeqCst);
    });
    Effect::new(move || {
        let current = cursor.get();
        let _refresh = refresh.get();
        let context = context.clone();
        let serial = serial.clone();
        let token = serial.fetch_add(1, Ordering::SeqCst) + 1;
        data.set(None);
        spawn_local(async move {
            let result = context.client.list_processes(current.as_deref()).await;
            if context.current(generation) && serial.load(Ordering::SeqCst) == token {
                if result.as_ref().is_err_and(UiError::unauthenticated) {
                    context.expired();
                } else {
                    data.set(Some(result));
                }
            }
        });
    });
    view! {<div class="page-heading"><p class="eyebrow">"WORKFLOWS AND METADATA"</p><h1>"Data models"</h1><p>"Define research workflows and the metadata connected to every node."</p></div>
        <div class="toolbar">{ready.supports("create_process").then(||view!{<a class="button" href="/processes/new">"New data model"</a>})}<button class="secondary" disabled=move||data.get().is_none() on:click=move|_|{cursor.set(None);refresh.update(|n|*n+=1);}>"Refresh data models"</button><button class="quiet" disabled=move||cursor.get().is_none() on:click=move|_|cursor.set(None)>"First page"</button></div>
        {move||match data.get(){None=>view!{<p role="status">"Loading process definitions…"</p>}.into_any(),Some(Err(e))=>view!{<p class="error" role="alert">{e.message().to_owned()}</p>}.into_any(),Some(Ok(page))=>{
            let next=match page.page.next_cursor{Nullable::Value(value)=>Some(value),Nullable::Null=>None};
            if page.items.is_empty(){view!{<section class="panel empty-state"><h2>"No data models to show"</h2><p>"Start with supplied metadata models and define a workflow."</p></section>}.into_any()}
            else{view!{<div class="catalog-list">{page.items.into_iter().map(|record|view!{<article class="panel"><h2><a href=processes::link(&record.id.0,None)>{record.name.clone()}</a></h2><p>{record.purpose.clone()}</p><span class="status-pill">{processes::state_label(&record)}</span><p class="muted">{format!("{} nodes · revision {}",record.steps.len(),record.revision.0)}</p></article>}).collect_view()}</div><div class="pagination"><button class="secondary" disabled=next.is_none() on:click=move|_|cursor.set(next.clone())>"Next page"</button></div>}.into_any()}
        }}}
    }
}

#[component]
pub fn Process(id: Option<String>, revision: Option<String>, ready: ReadySession) -> impl IntoView {
    let context = use_context::<Context>().expect("application context");
    let generation = context.generation();
    let data = RwSignal::new(None::<Result<Option<dto::ProcessDefinition>, UiError>>);
    let reload = RwSignal::new(0_u64);
    let readonly = revision.is_some();
    let requested = id.clone();
    let loaded = context.clone();
    let serial = Arc::new(AtomicU64::new(0));
    let stopped = serial.clone();
    on_cleanup(move || {
        stopped.fetch_add(1, Ordering::SeqCst);
    });
    Effect::new(move || {
        let _reload = reload.get();
        let context = loaded.clone();
        let id = requested.clone();
        let revision = revision.clone();
        let serial = serial.clone();
        let token = serial.fetch_add(1, Ordering::SeqCst) + 1;
        data.set(None);
        spawn_local(async move {
            let result = match id {
                Some(id) => context
                    .client
                    .get_process(&id, revision.as_deref())
                    .await
                    .map(Some),
                None => Ok(None),
            };
            if context.current(generation) && serial.load(Ordering::SeqCst) == token {
                if result.as_ref().is_err_and(UiError::unauthenticated) {
                    context.expired();
                } else {
                    data.set(Some(result));
                }
            }
        });
    });
    view! {<a class="back-link" href="/processes">"← Data models"</a>
        {move||match data.get(){None=>view!{<p role="status">"Loading process definition…"</p>}.into_any(),Some(Err(e))=>view!{<section class="panel error" role="alert"><h1>"Data model unavailable"</h1><p>{e.message().to_owned()}</p><button class="secondary" on:click=move|_|reload.update(|n|*n+=1)>"Try again"</button></section>}.into_any(),Some(Ok(record))=>view!{<editor::Editor initial=record readonly=readonly ready=ready.clone() context=context.clone() generation=generation/>}.into_any()}}
    }
}
