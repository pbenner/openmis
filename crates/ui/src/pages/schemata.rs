//! Supplied metadata-model discovery, separate from native activation.
use crate::{app::Context, catalog, transport::UiError};
use leptos::{prelude::*, task::spawn_local};
use openmis_contracts::{dto, values::Nullable};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

mod definitions;

#[component]
pub fn Schemata(can_inspect: bool) -> impl IntoView {
    let context = use_context::<Context>().expect("application context");
    let generation = context.generation();
    let cursor = RwSignal::new(None::<String>);
    let refresh = RwSignal::new(0_u64);
    let data = RwSignal::new(None::<Result<dto::SchemaCatalogPage, UiError>>);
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
            let result = context.client.list_schema_catalog(current.as_deref()).await;
            if context.current(generation) && serial.load(Ordering::SeqCst) == token {
                if result.as_ref().is_err_and(UiError::unauthenticated) {
                    context.expired();
                } else {
                    data.set(Some(result));
                }
            }
        });
    });
    view! {
        <div class="page-heading"><p class="eyebrow">"REUSABLE DEFINITIONS"</p><h1>"Metadata models"</h1><p>"Explore supplied types, properties and vocabularies for your research."</p></div>
        <p class="catalog-explanation">"Metadata models provide reusable definitions. A data model combines a process definition with the metadata bound to each workflow node."</p>
        <div class="toolbar"><button class="secondary" disabled=move||data.get().is_none() on:click=move|_|{cursor.set(None);refresh.update(|n|*n+=1);}>"Refresh catalog"</button><button class="quiet" disabled=move||cursor.get().is_none() on:click=move|_|cursor.set(None)>"First page"</button></div>
        {move||match data.get() {
            None=>view!{<section class="panel" role="status">"Loading supplied metadata models…"</section>}.into_any(),
            Some(Err(error))=>view!{<section class="panel error" role="alert"><h2>"Catalog unavailable"</h2><p>{error.message().to_owned()}</p><p>"Refresh the catalog to load the currently available releases."</p></section>}.into_any(),
            Some(Ok(page))=>{
                let next=match page.page.next_cursor {Nullable::Value(value)=>Some(value),Nullable::Null=>None};
                if page.items.is_empty() {view!{<section class="panel empty-state"><h2>"No supplied metadata models"</h2><p>"Contact your installation administrator to make approved metadata models available."</p></section>}.into_any()}
                else {view!{<div class="catalog-list">{page.items.into_iter().map(|entry|view!{<CatalogCard entry=entry can_inspect=can_inspect/>}).collect_view()}</div>
                    <div class="pagination"><button class="secondary" disabled=next.is_none() on:click=move|_|cursor.set(next.clone())>"Next page"</button></div>}.into_any()}
            }
        }}
    }
}

#[component]
fn Source(repository: String) -> impl IntoView {
    match catalog::source_link(&repository) {
        Some(href)=>view!{<a href=href rel="noreferrer noopener" target="_blank">{repository}<span class="visually-hidden">" (opens in a new tab)"</span></a>}.into_any(),
        None=>view!{<span>{repository}</span>}.into_any(),
    }
}

#[component]
fn CatalogCard(entry: dto::SchemaCatalogEntry, can_inspect: bool) -> impl IntoView {
    let availability = catalog::availability(&entry);
    let approval = catalog::approval(&entry);
    let link = catalog::release_link(&entry.id.0);
    view! {<article class="panel catalog-card"><div class="status-heading"><h2>{entry.package_id}</h2><span class="status-pill">{availability}</span></div>
        <p class="muted">{entry.provider}</p><dl class="details"><dt>"Version"</dt><dd>{entry.version}</dd><dt>"Generation"</dt><dd>{entry.generation}</dd>
        <dt>"Source"</dt><dd><Source repository=entry.source_repository/></dd><dt>"Source revision"</dt><dd>{entry.source_revision}</dd>
        <dt>"Source maintainers"</dt><dd>{entry.authority_ids.into_iter().map(|id|id.0).collect::<Vec<_>>().join(", ")}</dd><dt>"Approval basis"</dt><dd>{approval}</dd></dl>
        {can_inspect.then(||view!{<a class="button secondary" href=link>"Inspect definitions"</a>})}
    </article>}
}

#[component]
pub fn Schema(id: String) -> impl IntoView {
    let context = use_context::<Context>().expect("application context");
    let generation = context.generation();
    let refresh = RwSignal::new(0_u64);
    let data = RwSignal::new(None::<Result<Arc<catalog::CatalogIndex>, UiError>>);
    let serial = Arc::new(AtomicU64::new(0));
    let stopped = serial.clone();
    on_cleanup(move || {
        stopped.fetch_add(1, Ordering::SeqCst);
    });
    Effect::new(move || {
        let _refresh = refresh.get();
        let context = context.clone();
        let id = id.clone();
        let serial = serial.clone();
        let token = serial.fetch_add(1, Ordering::SeqCst) + 1;
        data.set(None);
        spawn_local(async move {
            let result = context
                .client
                .get_schema_release(&id)
                .await
                .map(|release| Arc::new(catalog::CatalogIndex::new(Arc::new(release))));
            if context.current(generation) && serial.load(Ordering::SeqCst) == token {
                if result.as_ref().is_err_and(UiError::unauthenticated) {
                    context.expired();
                } else {
                    data.set(Some(result));
                }
            }
        });
    });
    view! {<a class="back-link" href="/schemata">"← Metadata models"</a>
        <div class="toolbar"><button class="secondary" disabled=move||data.get().is_none() on:click=move|_|refresh.update(|n|*n+=1)>"Refresh definitions"</button></div>
        {move||match data.get() {
            None=>view!{<section class="panel" role="status"><h1>"Loading metadata model…"</h1><p>"Retrieving the complete supplied definitions."</p></section>}.into_any(),
            Some(Err(error))=>view!{<section class="panel error" role="alert"><h1>"Definitions unavailable"</h1><p>{error.message().to_owned()}</p><p>"Refresh definitions to try again, or return to the catalog."</p></section>}.into_any(),
            Some(Ok(catalog))=>view!{<ReleaseDetails catalog=catalog/>}.into_any(),
        }}
    }
}

#[component]
fn ReleaseDetails(catalog: Arc<catalog::CatalogIndex>) -> impl IntoView {
    let release = catalog.release.clone();
    let b = &release.bundle.0;
    let entry = &release.entry;
    let status = catalog::availability(entry);
    let authorities = entry
        .authority_ids
        .iter()
        .map(|id| id.0.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let capabilities = entry.required_capabilities.join(", ");
    let dependencies = b
        .dependencies
        .iter()
        .map(|d| format!("{} · {} · {}", d.package_id.0, d.version, d.generation))
        .collect::<Vec<_>>();
    view! {<div class="page-heading"><p class="eyebrow">"METADATA MODEL"</p><h1>{b.package.name.clone()}</h1><p>{b.package.description.r#default.clone()}</p></div>
        <section class="panel catalog-provenance"><div class="status-heading"><span class="status-pill">{status}</span><h2>"Source and revision"</h2></div>
            <dl class="details"><dt>"Provider"</dt><dd>{entry.provider.clone()}</dd><dt>"Version"</dt><dd>{entry.version.clone()}</dd><dt>"Generation"</dt><dd>{entry.generation.clone()}</dd>
            <dt>"Source"</dt><dd><Source repository=entry.source_repository.clone()/></dd><dt>"Source revision"</dt><dd>{entry.source_revision.clone()}</dd>
            <dt>"Release identity"</dt><dd>{entry.id.0.clone()}</dd><dt>"Content digest"</dt><dd class="record-id">{entry.content_digest.clone()}</dd>
            <dt>"Source maintainers"</dt><dd>{authorities}</dd><dt>"Approval basis"</dt><dd>{catalog::approval(entry)}</dd></dl>
            <p class="notice">"Inspection does not activate definitions. Availability here does not establish compatibility with the current installation. Activation requires a separate compatibility and source-review check."</p>
            <details><summary>"Requirements and provenance"</summary><dl class="details"><dt>"Required capabilities"</dt><dd>{if capabilities.is_empty(){"None declared".into()}else{capabilities}}</dd>
                <dt>"Dependencies"</dt><dd>{if dependencies.is_empty(){"None declared".into()}else{dependencies.join("; ")}}</dd>
                <dt>"Source release"</dt><dd>{b.provenance.source_release.clone()}</dd><dt>"Prepared"</dt><dd>{b.provenance.prepared_at.clone()}</dd>
                <dt>"Licenses"</dt><dd>{b.provenance.licenses.iter().map(|l|format!("{}: {}",l.expression,l.notice)).collect::<Vec<_>>().join("; ")}</dd></dl></details>
        </section>
        <definitions::Definitions catalog=catalog/>
    }
}
