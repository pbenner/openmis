use crate::{app::Context, proposals, state::ReadySession, transport::UiError};
use leptos::{prelude::*, task::spawn_local};
use openmis_contracts::{dto, values::Nullable};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};
mod additions;
mod definitions;
mod editor;
mod review;
mod save;

#[component]
pub fn Proposals(ready: ReadySession) -> impl IntoView {
    let context = use_context::<Context>().expect("application context");
    let generation = context.generation();
    let cursor = RwSignal::new(None::<String>);
    let refresh = RwSignal::new(0_u64);
    let data = RwSignal::new(None::<Result<Arc<dto::SchemaProposalPage>, UiError>>);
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
            let result = context
                .client
                .list_schema_proposals(current.as_deref())
                .await
                .map(Arc::new);
            if context.current(generation) && serial.load(Ordering::SeqCst) == token {
                if result.as_ref().is_err_and(UiError::unauthenticated) {
                    context.expired();
                } else {
                    data.set(Some(result));
                }
            }
        });
    });
    view! {<div class="page-heading"><p class="eyebrow">"SOURCE REVIEW"</p><h1>"Metadata proposals"</h1><p>"Propose changes to supplied metadata models. Pending definitions remain inactive."</p></div>
        <div class="toolbar">{ready.supports("create_schema_proposal").then(||view!{<a class="button" href="/schema-proposals/new">"New metadata proposal"</a>})}<button class="secondary" disabled=move||data.get().is_none() on:click=move|_|{cursor.set(None);refresh.update(|n|*n+=1);}>"Refresh proposals"</button><button class="quiet" disabled=move||cursor.get().is_none() on:click=move|_|cursor.set(None)>"First page"</button></div>
        {move||match data.get(){None=>view!{<p role="status">"Loading metadata proposals…"</p>}.into_any(),Some(Err(e))=>view!{<p class="error" role="alert">{e.message().to_owned()}</p>}.into_any(),Some(Ok(page))=>{
            let next=match &page.page.next_cursor{Nullable::Value(value)=>Some(value.clone()),Nullable::Null=>None};
            if page.items.is_empty(){view!{<section class="panel empty-state"><h2>"No metadata proposals to show"</h2><p>"Select a supplied metadata model to propose an extension."</p></section>}.into_any()}
            else{view!{<div class="catalog-list">{page.items.iter().map(|record|view!{<article class="panel"><h2><a href=proposals::link(&record.id.0,None)>{record.title.clone()}</a></h2><p>{record.rationale.clone()}</p><span class="status-pill">{proposals::state_label(&record.state)}</span><p class="muted">{format!("Audit revision {} · candidate {}",record.revision.0,record.candidate_revision.0)}</p></article>}).collect_view()}</div><div class="pagination"><button class="secondary" disabled=next.is_none() on:click=move|_|cursor.set(next.clone())>"Next page"</button></div>}.into_any()}
        }}}
    }
}

#[component]
pub fn Proposal(
    id: Option<String>,
    revision: Option<String>,
    ready: ReadySession,
) -> impl IntoView {
    let context = use_context::<Context>().expect("application context");
    let generation = context.generation();
    let data = RwSignal::new(None::<Result<Option<Arc<dto::SchemaProposal>>, UiError>>);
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
                    .get_schema_proposal(&id, revision.as_deref())
                    .await
                    .map(|value| Some(Arc::new(value))),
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
    view! {<a class="back-link" href="/schema-proposals">"← Metadata proposals"</a>
        {move||match data.get(){None=>view!{<p role="status">"Loading metadata proposal…"</p>}.into_any(),Some(Err(e))=>view!{<section class="panel error" role="alert"><h1>"Metadata proposal unavailable"</h1><p>{e.message().to_owned()}</p><button class="secondary" on:click=move|_|reload.update(|n|*n+=1)>"Try again"</button></section>}.into_any(),Some(Ok(record))=>view!{<editor::Editor initial=record readonly=readonly ready=ready.clone() context=context.clone() generation=generation/>}.into_any()}}
    }
}
