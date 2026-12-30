use crate::{
    app::Context,
    browser,
    components::{load::Load, receipt::Receipt},
    models,
    state::ReadySession,
    transport::UiError,
};
use leptos::{prelude::*, task::spawn_local};
use openmis_contracts::{dto, values::Nullable};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
mod changes;
mod mutation;
use mutation::{Intent, Result as Outcome};
#[derive(Clone)]
struct Choice {
    source: dto::ApprovedSchemaSource,
    label: String,
    eligible: bool,
}
#[derive(Clone)]
struct Choices {
    items: Vec<Choice>,
    next: Option<String>,
}
#[component]
pub fn NewPreview(ready: ReadySession) -> impl IntoView {
    let context = use_context::<Context>().expect("application context");
    let generation = context.generation();
    let source = RwSignal::new(None::<dto::ApprovedSchemaSource>);
    let created = RwSignal::new(None::<Arc<dto::ModelPreview>>);
    let receipt = Receipt::<Intent>::new(move |result| {
        if let Outcome::Preview(preview) = result {
            created.set(Some(preview));
        }
    });
    let caps = Load::<dto::Capabilities>::new();
    let capabilities = caps.data;
    let refresh = RwSignal::new(0_u64);
    let caps_context = context.clone();
    Effect::new(move || {
        let _ = refresh.get();
        let client = caps_context.client.clone();
        caps.fetch(caps_context.clone(), generation, async move {
            client.get_capabilities().await
        });
    });
    let mode = RwSignal::new(
        if ready.supports("list_schema_catalog") {
            "catalog"
        } else {
            "proposal"
        }
        .to_owned(),
    );
    let cursor = RwSignal::new(None::<String>);
    let choices = Load::<Choices>::new();
    let data = choices.data;
    let source_refresh = RwSignal::new(0_u64);
    let source_context = context.clone();
    let catalog_supported = ready.supports("list_schema_catalog");
    let proposals_supported = ready.supports("list_schema_proposals");
    Effect::new(move || {
        let mode = mode.get();
        let cursor = cursor.get();
        let _ = source_refresh.get();
        source.set(None);
        let client = source_context.client.clone();
        choices.fetch(source_context.clone(), generation, async move {
            if mode == "catalog" && catalog_supported {
                let page = client.list_schema_catalog(cursor.as_deref()).await?;
                Ok(Choices {
                    items: page
                        .items
                        .into_iter()
                        .map(|e| Choice {
                            source: dto::ApprovedSchemaSource::CatalogRelease {
                                schema_release_id: e.id.clone(),
                            },
                            label: format!(
                                "{} · {} · {} · {} · {}",
                                e.package_id,
                                e.generation,
                                e.version,
                                crate::catalog::availability(&e),
                                crate::catalog::approval(&e)
                            ),
                            eligible: !matches!(
                                e.availability,
                                dto::SchemaCatalogEntryAvailability::Blocked
                                    | dto::SchemaCatalogEntryAvailability::Withdrawn
                            ),
                        })
                        .collect(),
                    next: match page.page.next_cursor {
                        Nullable::Null => None,
                        Nullable::Value(v) => Some(v),
                    },
                })
            } else if mode == "proposal" && proposals_supported {
                let page = client.list_schema_proposals(cursor.as_deref()).await?;
                Ok(Choices {
                    items: page
                        .items
                        .into_iter()
                        .map(|p| Choice {
                            source: dto::ApprovedSchemaSource::ApprovedProposal {
                                proposal_id: p.id,
                                candidate_revision: p.candidate_revision,
                            },
                            label: format!(
                                "{} · {}",
                                p.title,
                                crate::proposals::state_label(&p.state)
                            ),
                            eligible: p.state == dto::SchemaProposalState::Approved,
                        })
                        .collect(),
                    next: match page.page.next_cursor {
                        Nullable::Null => None,
                        Nullable::Value(v) => Some(v),
                    },
                })
            } else {
                Ok(Choices {
                    items: vec![],
                    next: None,
                })
            }
        });
    });
    let lock = receipt.clone();
    let locked = Signal::derive(move || lock.locked() || created.with(|p| p.is_some()));
    let writable = Signal::derive(move || {
        capabilities.with(|c|matches!(c,Some(Ok(c)) if models::writable(c)&&c.api_version=="1"&&c.operations.iter().any(|op|op=="preview_model")))
    });
    let submit = receipt.clone();
    let submit_context = context.clone();
    let create = move |_| {
        if locked.get_untracked() || !writable.get_untracked() {
            return;
        }
        let (Some(source), Some(Ok(caps))) = (source.get_untracked(), capabilities.get_untracked())
        else {
            return;
        };
        submit.submit(
            submit_context.clone(),
            generation,
            Intent::Preview(Arc::new(dto::PreviewModelRequest {
                source,
                expected_model_revision: caps.model_revision.clone(),
            })),
        );
    };
    view! {<a class="back-link" href="/models">"← Installed metadata models"</a><div class="page-heading"><p class="eyebrow">"APPROVED SOURCE"</p><h1>"Create activation preview"</h1><p>"Compare an exact catalog release or source-approved proposal with the current native metadata. Creating a preview does not activate definitions."</p></div>
        <section class="panel"><h2>"Current installation"</h2><CapabilityStatus data=capabilities/><button class="secondary" disabled=move||locked.get() on:click=move|_|refresh.update(|n|*n+=1)>"Refresh installation revision"</button></section>
        <section class="panel"><h2>"Choose an approved source"</h2><fieldset disabled=move||locked.get()><div class="management-form"><label for="preview-source-kind">"Source kind"</label><select id="preview-source-kind" prop:value=move||mode.get() on:change=move|e|{mode.set(event_target_value(&e));cursor.set(None);}><option value="catalog" disabled=!catalog_supported>"Catalog metadata release"</option><option value="proposal" disabled=!proposals_supported>"Source-approved proposal"</option></select>
            <label for="preview-source">"Exact source"</label><select id="preview-source" prop:value=move||data.with(|page|source.with(|source|page.as_ref().and_then(|p|p.as_ref().ok()).and_then(|p|p.items.iter().position(|c|Some(&c.source)==source.as_ref())).map(|i|i.to_string()).unwrap_or_default())) on:change=move|e|{let index=event_target_value(&e).parse::<usize>().ok();source.set(data.with_untracked(|p|p.as_ref().and_then(|p|p.as_ref().ok()).and_then(|p|index.and_then(|i|p.items.get(i))).filter(|c|c.eligible).map(|c|c.source.clone())));}><option value="">"Select an exact source"</option>{move||data.with(|p|p.as_ref().and_then(|p|p.as_ref().ok()).map(|p|p.items.iter().enumerate().map(|(i,c)|view!{<option value=i.to_string() disabled=!c.eligible>{c.label.clone()}</option>}).collect_view()))}</select>
            {move||data.with(|p|match p{None=>Some(view!{<p role="status">"Loading available sources…"</p>}.into_any()),Some(Err(e))=>Some(view!{<p class="error" role="alert">{e.message().to_owned()}</p>}.into_any()),Some(Ok(p)) if p.items.is_empty()=>Some(view!{<p>"No sources to show on this page."</p>}.into_any()),_=>None})}
            <div class="toolbar"><button class="quiet" disabled=move||data.with(|p|!matches!(p,Some(Ok(p)) if p.next.is_some())) on:click=move|_|cursor.set(data.with_untracked(|p|p.as_ref().and_then(|p|p.as_ref().ok()).and_then(|p|p.next.clone())))>"Next source page"</button><button class="quiet" on:click=move|_|{cursor.set(None);source_refresh.update(|n|*n+=1);}>"Refresh approved sources"</button></div>
        </div></fieldset>{move||source.get().map(|s|view!{<p><a href=models::source_link(&s) target="_blank" rel="noopener">{models::source_label(&s)}</a></p>})}<p>"All required source approvals are verified again by the server. Pending, rejected and superseded proposals cannot be selected."</p>
        <button disabled=move||locked.get()||!writable.get()||source.get().is_none() on:click=create>"Create preview"</button></section>
        <crate::components::receipt::Feedback form=receipt context=context generation=generation dirty=Signal::derive(||false) status_label="Refresh preview status"/>
        {move||created.get().map(|p|view!{<section class="panel"><h2>"Preview ready for inspection"</h2><p>{if p.can_apply{"Review the changes and their impact before activating."}else{"This preview contains blockers. Inspect them before continuing."}}</p><a class="button" href=models::preview_link(&p.id.0)>"Inspect this activation preview"</a></section>})}
    }
}
#[component]
fn CapabilityStatus(
    data: RwSignal<Option<std::result::Result<Arc<dto::Capabilities>, UiError>>>,
) -> impl IntoView {
    view! {{move||match data.get(){None=>view!{<p role="status">"Checking current installation revision…"</p>}.into_any(),Some(Err(e))=>view!{<p class="error" role="alert">{e.message().to_owned()}</p>}.into_any(),Some(Ok(c))=>{
        let writable=models::writable(&c);view!{<p class="record-id">{format!("Current native model revision: {}",if c.model_revision.0.is_empty(){"Unavailable"}else{&c.model_revision.0})}</p><p class="notice">{if writable{"OpenMIS has write access. Permissions and the native revision are checked again for each request."}else{"Activation requires OpenMIS write ownership and current administrator access. The native revision is unavailable or writes are paused."}}</p>}.into_any()
    }}}}
}
#[component]
pub fn Preview(id: String, ready: ReadySession) -> impl IntoView {
    let context = use_context::<Context>().expect("application context");
    let generation = context.generation();
    let refresh = RwSignal::new(0_u64);
    let load = Load::<dto::ModelPreview>::new();
    let data = load.data;
    let caps = Load::<dto::Capabilities>::new();
    let capabilities = caps.data;
    let read_context = context.clone();
    Effect::new(move || {
        let _ = refresh.get();
        let id = id.clone();
        let client = read_context.client.clone();
        load.fetch(read_context.clone(), generation, async move {
            let value = client.get_model_preview(&id).await?;
            if value.id.0 != id {
                return Err(UiError::Protocol);
            }
            Ok(value)
        });
        let client = read_context.client.clone();
        caps.fetch(read_context.clone(), generation, async move {
            client.get_capabilities().await
        });
    });
    let applied = RwSignal::new(None::<Arc<dto::ModelApplication>>);
    let receipt = Receipt::<Intent>::new(move |result| {
        if let Outcome::Applied(value) = result {
            applied.set(Some(value));
        }
    });
    let lock = receipt.clone();
    let locked = Signal::derive(move || lock.locked() || applied.with(|p| p.is_some()));
    let now = RwSignal::new(js_sys::Date::now());
    let alive = Arc::new(AtomicBool::new(true));
    let stopped = alive.clone();
    on_cleanup(move || stopped.store(false, Ordering::SeqCst));
    spawn_local(async move {
        while alive.load(Ordering::SeqCst) {
            if browser::delay(1000).await.is_err() || !alive.load(Ordering::SeqCst) {
                break;
            }
            now.set(js_sys::Date::now());
        }
    });
    let enabled = Signal::derive(move || {
        data.with(|p| {
            capabilities.with(|c| match (p, c) {
                (Some(Ok(p)), Some(Ok(c))) => models::can_apply(
                    p,
                    models::writable(c)
                        && c.api_version == "1"
                        && c.model_revision == p.current_model_revision
                        && c.operations.iter().any(|op| op == "apply_model_preview"),
                    locked.get(),
                    Some(js_sys::Date::parse(&p.expires_at.0)),
                    now.get(),
                ),
                _ => false,
            })
        })
    });
    let submit = receipt.clone();
    let submit_context = context.clone();
    let apply = move |_| {
        if !enabled.get_untracked() {
            return;
        }
        if let Some(Ok(preview)) = data.get_untracked() {
            submit.submit(submit_context.clone(), generation, Intent::Apply(preview));
        }
    };
    view! {<a class="back-link" href="/models">"← Installed metadata models"</a><div class="page-heading"><p class="eyebrow">"NATIVE METADATA COMPARISON"</p><h1>"Activation preview"</h1><p>"Review the approved source, definition changes, affected records and blockers before activation."</p></div>
        <button class="secondary" disabled=move||locked.get() on:click=move|_|refresh.update(|n|*n+=1)>"Refresh preview and installation"</button>
        {move||match data.get(){None=>view!{<p role="status">"Loading activation preview…"</p>}.into_any(),Some(Err(e))=>view!{<p class="error" role="alert">{e.message().to_owned()}</p>}.into_any(),Some(Ok(p))=>{
            let expiry=js_sys::Date::parse(&p.expires_at.0);
            view!{<section class="panel"><h2>"Exact approved source"</h2><p><a href=models::source_link(&p.source) target="_blank" rel="noopener">{models::source_label(&p.source)}</a></p><dl class="definition-fields"><dt>"Preview revision"</dt><dd class="record-id">{p.revision.0.clone()}</dd><dt>"Source bundle revision"</dt><dd class="record-id">{p.bundle_revision.clone()}</dd><dt>"Compared native revision"</dt><dd class="record-id">{p.current_model_revision.0.clone()}</dd><dt>"Expires at"</dt><dd>{p.expires_at.0.clone()}</dd></dl><Show when={move||!expiry.is_finite()||now.get()>=expiry}><p class="notice">"This preview has expired. Create a new preview before activation."</p></Show>
                {(!p.can_apply).then(||view!{<p class="notice">"The server does not permit activation of this preview."</p>})}
            </section><changes::Changes preview=p/>}.into_any()
        }}}
        <section class="panel"><h2>"Activation readiness"</h2><CapabilityStatus data=capabilities/>
            <Show when=move||data.with(|p|capabilities.with(|c|matches!((p,c),(Some(Ok(p)),Some(Ok(c))) if !c.model_revision.0.is_empty()&&p.current_model_revision!=c.model_revision)))><p class="notice">"Native metadata changed after this preview. Create a new preview to inspect the current changes."</p></Show>
            <p>"Activation checks current source review, permissions, native revision and record impacts again. A pending operation has not completed activation."</p>
            {ready.supports("apply_model_preview").then(||view!{<button disabled=move||!enabled.get() on:click=apply>"Activate this metadata model"</button>})}
            {ready.supports("preview_model").then(||view!{<p><a href="/model-previews/new">"Create a new activation preview"</a></p>})}
        </section>
        <crate::components::receipt::Feedback form=receipt context=context generation=generation dirty=Signal::derive(||false) status_label="Refresh activation status"/>
        {move||applied.get().map(|value|view!{<super::models::Application value=value/>})}
    }
}
