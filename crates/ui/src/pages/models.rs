use crate::{
    app::Context, browser, components::load::Load, management, models, proposals,
    state::ReadySession, transport::UiError,
};
use leptos::{prelude::*, task::spawn_local};
use openmis_contracts::{Wire, dto, values::Nullable};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};
#[component]
pub fn Models(ready: ReadySession) -> impl IntoView {
    let context = use_context::<Context>().expect("application context");
    let generation = context.generation();
    let load = Load::<dto::ModelPage>::new();
    let data = load.data;
    let cursor = RwSignal::new(None::<String>);
    let refresh = RwSignal::new(0_u64);
    Effect::new(move || {
        let cursor = cursor.get();
        let _ = refresh.get();
        let client = context.client.clone();
        load.fetch(context.clone(), generation, async move {
            client.list_models(cursor.as_deref()).await
        });
    });
    view! {<div class="page-heading"><p class="eyebrow">"METADATA ACTIVATION"</p><h1>"Installed metadata models"</h1><p>"Inspect models whose activation completed on this installation. Available source releases can be inspected separately."</p></div>
        <div class="toolbar"><a href="/schemata">"Browse supplied metadata"</a>{ready.supports("preview_model").then(||view!{<a class="button" href="/model-previews/new">"Create activation preview"</a>})}{ready.supports("list_model_applications").then(||view!{<a href="/model-applications">"Application history"</a>})}<button class="secondary" on:click=move|_|{cursor.set(None);refresh.update(|n|*n+=1);}>"Refresh installed models"</button><button class="quiet" disabled=move||cursor.get().is_none() on:click=move|_|cursor.set(None)>"First page"</button></div>
        {move||match data.get(){None=>view!{<p role="status">"Loading installed metadata…"</p>}.into_any(),Some(Err(e))=>view!{<p class="error" role="alert">{e.message().to_owned()}</p>}.into_any(),Some(Ok(page))=>{
            let next=match &page.page.next_cursor{Nullable::Null=>None,Nullable::Value(v)=>Some(v.clone())};
            view!{<div class="catalog-list">{page.items.is_empty().then(||view!{<section class="panel"><h2>"No activated models to show"</h2><p>"Supplied definitions remain available for inspection and process design. Activation requires a valid approved-source preview."</p></section>})}{page.items.iter().map(|m|view!{<article class="panel"><h2><a href=models::link(&m.id.0)>{m.package_id.clone()}</a></h2><span class="status-pill">"Activated"</span><p>{format!("Version {} · {}",m.version,m.installed_at.0)}</p><p class="record-id">{format!("Model revision {}",m.model_revision.0)}</p></article>}).collect_view()}</div><div class="pagination"><button class="secondary" disabled=next.is_none() on:click=move|_|cursor.set(next.clone())>"Next installed models"</button></div>}.into_any()
        }}}
    }
}
#[component]
pub fn Model(id: String, ready: ReadySession) -> impl IntoView {
    let context = use_context::<Context>().expect("application context");
    let generation = context.generation();
    let refresh = RwSignal::new(0_u64);
    let load = Load::<dto::InstalledModel>::new();
    let data = load.data;
    let requested = id.clone();
    let request_context = context.clone();
    Effect::new(move || {
        let _ = refresh.get();
        let id = requested.clone();
        let client = request_context.client.clone();
        load.fetch(request_context.clone(), generation, async move {
            let value = client.get_model(&id).await?;
            if value.id.0 != id {
                return Err(UiError::Protocol);
            }
            Ok(value)
        });
    });
    let error = RwSignal::new(None::<String>);
    let downloading = RwSignal::new(false);
    let serial = Arc::new(AtomicU64::new(0));
    let stopped = serial.clone();
    on_cleanup(move || {
        stopped.fetch_add(1, Ordering::SeqCst);
    });
    let download_context = context.clone();
    let download = move |_| {
        if downloading.get_untracked() {
            return;
        }
        let Some(Ok(prior)) = data.get_untracked() else {
            return;
        };
        let context = download_context.clone();
        let serial = serial.clone();
        let token = serial.fetch_add(1, Ordering::SeqCst) + 1;
        downloading.set(true);
        error.set(None);
        spawn_local(async move {
            let result = async {
                let bundle = context.client.export_model_bundle(&prior.id.0).await?;
                let latest = context.client.get_model(&prior.id.0).await?;
                if latest != *prior
                    || bundle.0.package.id.0 != prior.package_id
                    || bundle.0.package.version != prior.version
                {
                    return Err(UiError::Protocol);
                }
                bundle.to_json().map_err(|_| UiError::Protocol)
            }
            .await;
            if !context.current(generation) || serial.load(Ordering::SeqCst) != token {
                return;
            }
            let result = match result {
                Ok(json) => {
                    browser::download_metadata(
                        &context,
                        generation,
                        &json,
                        crate::artifacts::MetadataSource::ActivatedModel {
                            model_id: prior.id.0.clone(),
                        },
                    )
                    .await
                }
                Err(e) => Err(e),
            };
            if !context.current(generation) || serial.load(Ordering::SeqCst) != token {
                return;
            }
            downloading.set(false);
            match result {
                Ok(()) => {}
                Err(e) if e.unauthenticated() => context.expired(),
                Err(e) => error.set(Some(format!(
                    "{} Refresh the installed model before exporting again.",
                    e.message()
                ))),
            }
        });
    };
    view! {<a class="back-link" href="/models">"← Installed metadata models"</a><div class="page-heading"><h1>"Installed metadata model"</h1><p>"The published activation record and its retained source bundle."</p></div><button class="secondary" disabled=move||downloading.get() on:click=move|_|refresh.update(|n|*n+=1)>"Refresh model status"</button>
        {move||match data.get(){None=>view!{<p role="status">"Loading model status…"</p>}.into_any(),Some(Err(e))=>view!{<p class="error" role="alert">{e.message().to_owned()}</p>}.into_any(),Some(Ok(m))=>view!{<section class="panel"><h2>{m.package_id.clone()}</h2><span class="status-pill">"Activated"</span><dl class="definition-fields"><dt>"Version"</dt><dd>{m.version.clone()}</dd><dt>"Installed at"</dt><dd>{m.installed_at.0.clone()}</dd><dt>"Installed by"</dt><dd>{m.installed_by.0.clone()}</dd><dt>"Source revision"</dt><dd class="record-id">{m.source_revision.clone()}</dd><dt>"Model revision"</dt><dd class="record-id">{m.model_revision.0.clone()}</dd></dl><h3>"Required capabilities"</h3><ul>{m.required_capabilities.iter().map(|c|view!{<li>{c.clone()}</li>}).collect_view()}</ul></section>}.into_any()}}
        {ready.supports("export_model_bundle").then(||view!{<button class="secondary" disabled=move||downloading.get()||!matches!(data.get(),Some(Ok(_))) on:click=download>"Export activated source bundle"</button>})}
        <Show when=move||downloading.get()><p role="status">"Reading the retained source bundle…"</p></Show>{move||error.get().map(|e|view!{<p class="error" role="alert">{e}</p>})}
        {ready.supports("list_model_applications").then(||view!{<History model=Some(id) context=context generation=generation/>})}
    }
}
#[component]
pub fn Applications() -> impl IntoView {
    let context = use_context::<Context>().expect("application context");
    let generation = context.generation();
    view! {<a class="back-link" href="/models">"← Installed metadata models"</a><div class="page-heading"><h1>"Metadata application history"</h1><p>"Completed activations retain their exact source and review evidence."</p></div><History model=None context=context generation=generation/>}
}
#[component]
pub(super) fn History(model: Option<String>, context: Context, generation: u64) -> impl IntoView {
    let cursor = RwSignal::new(None::<String>);
    let refresh = RwSignal::new(0_u64);
    let load = Load::<dto::ModelApplicationPage>::new();
    let data = load.data;
    Effect::new(move || {
        let cursor = cursor.get();
        let _ = refresh.get();
        let model = model.clone();
        let client = context.client.clone();
        load.fetch(context.clone(), generation, async move {
            client
                .list_model_applications(model.as_deref(), cursor.as_deref())
                .await
        });
    });
    view! {<section class="panel"><h2>"Recorded applications"</h2><div class="toolbar"><button class="secondary" on:click=move|_|{cursor.set(None);refresh.update(|n|*n+=1);}>"Refresh application history"</button><button class="quiet" disabled=move||cursor.get().is_none() on:click=move|_|cursor.set(None)>"First history page"</button></div>
        {move||match data.get(){None=>view!{<p role="status">"Loading application history…"</p>}.into_any(),Some(Err(e))=>view!{<p class="error" role="alert">{e.message().to_owned()}</p>}.into_any(),Some(Ok(page))=>{
            let next=match &page.page.next_cursor{Nullable::Null=>None,Nullable::Value(v)=>Some(v.clone())};
            view!{{page.items.is_empty().then(||view!{<p>"No completed applications to show."</p>})}{page.items.iter().map(|value|view!{<Application value=Arc::new(value.clone())/>}).collect_view()}<div class="pagination"><button class="secondary" disabled=next.is_none() on:click=move|_|cursor.set(next.clone())>"Next applications"</button></div>}.into_any()
        }}}
    </section>}
}
#[component]
pub(super) fn Application(value: Arc<dto::ModelApplication>) -> impl IntoView {
    view! {<article class="panel model-application"><h3>{format!("Applied {}",value.applied_at.0)}</h3><dl class="definition-fields"><dt>"Application"</dt><dd class="record-id">{value.id.0.clone()}</dd><dt>"Model"</dt><dd><a href=models::link(&value.model_id.0)>{value.model_id.0.clone()}</a></dd><dt>"Actor"</dt><dd>{value.actor_id.0.clone()}</dd><dt>"Source revision"</dt><dd class="record-id">{value.source_revision.clone()}</dd><dt>"Published model revision"</dt><dd class="record-id">{value.model_revision.0.clone()}</dd></dl><p><a href=models::source_link(&value.source) target="_blank" rel="noopener">{models::source_label(&value.source)}</a></p><div class="toolbar"><a href=models::preview_link(&value.preview_id.0)>"Inspect activation preview"</a><a href=management::operation_link(&value.operation_id.0)>"Inspect activation operation"</a></div>
        <details><summary>"Source review evidence recorded at activation"</summary><p>"These are the observations retained with this application. Later source decisions may differ."</p>{value.review_evidence.is_empty().then(||view!{<p>"No proposal review observations were retained with this application."</p>})}{value.review_evidence.iter().map(|e|view!{<section class="evidence-record"><h4>{e.authority_id.0.clone()}</h4><p>{format!("{} · {}",proposals::decision_label(&e.decision),proposals::verification_label(&e.verification_state))}</p><dl class="definition-fields"><dt>"Repository"</dt><dd>{e.source_repository.clone()}</dd><dt>"Reviewer"</dt><dd>{e.reviewer_id.clone()}</dd><dt>"Evidence reference"</dt><dd>{e.evidence_uri.clone()}</dd><dt>"Policy revision"</dt><dd>{e.policy_revision.0.clone()}</dd><dt>"Candidate revision"</dt><dd>{e.candidate_revision.0.clone()}</dd><dt>"Candidate digest"</dt><dd class="record-id">{e.candidate_digest.clone()}</dd><dt>"Verified at"</dt><dd>{match &e.verified_at{Nullable::Null=>"Not verified".into(),Nullable::Value(t)=>t.0.clone()}}</dd><dt>"Reviewed baselines"</dt><dd>{e.base_schema_release_ids.iter().map(|r|view!{<p>{r.0.clone()}</p>}).collect_view()}</dd></dl></section>}).collect_view()}</details>
    </article>}
}
