use crate::components::workflow::WorkflowState;
use crate::{app::Context, catalog, transport::UiError};
use leptos::{prelude::*, task::spawn_local};
use openmis_contracts::{dto, values::Nullable};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

fn load_pinned(
    context: Context,
    generation: u64,
    state: WorkflowState,
    loading: RwSignal<bool>,
    can_inspect: bool,
) {
    if loading.get_untracked() {
        return;
    }
    let ids = state.draft.with_untracked(|d| d.schema_release_ids.clone());
    if ids.is_empty() {
        return;
    }
    if !can_inspect {
        state.error.set(Some(
            "This server cannot inspect the pinned definitions.".into(),
        ));
        return;
    }
    loading.set(true);
    state.error.set(None);
    spawn_local(async move {
        for id in ids {
            let result = context.client.get_schema_release(&id.0).await;
            if !context.current(generation) {
                return;
            }
            if !state
                .draft
                .with_untracked(|d| d.schema_release_ids.contains(&id))
            {
                continue;
            }
            match result {
                Ok(release) if release.entry.id == id => {
                    let result = state.metadata.try_update(|m| m.insert(Arc::new(release)));
                    if let Some(Err(message)) = result {
                        state.error.set(Some(message.into()));
                    }
                }
                Ok(_) => {
                    state.metadata.update(|m| m.remove(&id.0));
                    state.error.set(Some(
                        "The server returned a different pinned release.".into(),
                    ));
                }
                Err(e) if e.unauthenticated() => {
                    context.expired();
                    return;
                }
                Err(e) => {
                    state.metadata.update(|m| m.remove(&id.0));
                    state
                        .error
                        .set(Some(format!("Pinned release {}: {}", id.0, e.message())));
                }
            }
        }
        loading.set(false);
    });
}
#[component]
pub(super) fn MetadataPanel(
    state: WorkflowState,
    loading: RwSignal<bool>,
    context: Context,
    generation: u64,
    can_discover: bool,
    can_inspect: bool,
) -> impl IntoView {
    load_pinned(context.clone(), generation, state, loading, can_inspect);
    let cursor = RwSignal::new(None::<String>);
    let refresh = RwSignal::new(0_u64);
    let available = RwSignal::new(None::<Result<dto::SchemaCatalogPage, UiError>>);
    let selected = RwSignal::new(String::new());
    let serial = Arc::new(AtomicU64::new(0));
    let stopped = serial.clone();
    on_cleanup(move || {
        stopped.fetch_add(1, Ordering::SeqCst);
    });
    let discover = context.clone();
    Effect::new(move || {
        let current = cursor.get();
        let _refresh = refresh.get();
        if !can_discover {
            return;
        }
        let context = discover.clone();
        let serial = serial.clone();
        let token = serial.fetch_add(1, Ordering::SeqCst) + 1;
        available.set(None);
        selected.set(String::new());
        spawn_local(async move {
            let result = context.client.list_schema_catalog(current.as_deref()).await;
            if context.current(generation) && serial.load(Ordering::SeqCst) == token {
                if result.as_ref().is_err_and(UiError::unauthenticated) {
                    context.expired();
                } else {
                    available.set(Some(result));
                }
            }
        });
    });
    let reload = context.clone();
    let pin = context.clone();
    view! {<section class="panel metadata-picker" aria-label="Pinned metadata models"><h2>"Pinned releases"</h2><p>"Choose approved metadata models for this workflow. A newer catalog release never replaces an existing pin automatically."</p>
        <ul class="pinned-models">{move||state.draft.with(|d|d.schema_release_ids.clone()).into_iter().map(|id|{
            let identity=id.0.clone();let remove=id.0.clone();let label=id.0.clone();
            view!{<li><a href=catalog::release_link(&id.0) target="_blank" rel="noopener">{move||state.metadata.with(|m|m.get(&label).map(|c|format!("{} · {} · {}",c.release.entry.package_id,c.release.entry.version,c.release.entry.generation)).unwrap_or_else(||format!("{} (definitions unavailable)",label)))}</a>
                <button class="quiet" disabled=move||state.disabled.get()||loading.get()||state.draft.with(|d|crate::processes::pinned_in_use(d,&identity)) on:click=move|_|{state.draft.update(|d|d.schema_release_ids.retain(|id|id.0!=remove));state.metadata.update(|m|m.remove(&remove));}>"Unpin release"</button></li>}
        }).collect_view()}</ul><p class="muted">"Remove a release's node bindings before unpinning it."</p>
        <div class="toolbar"><button class="secondary" disabled=move||loading.get() on:click=move|_|load_pinned(reload.clone(),generation,state,loading,can_inspect)>"Reload pinned definitions"</button></div>
        <Show when=move||!state.disabled.get()&&can_discover><div class="release-picker"><label for="release-picker">"Metadata model release"</label><select id="release-picker" disabled=move||loading.get() prop:value=move||selected.get() on:change=move|event|selected.set(event_target_value(&event))><option value="">"Select an available release"</option>
            {move||available.get().and_then(Result::ok).map(|page|page.items.into_iter().filter(|e|matches!(e.availability,dto::SchemaCatalogEntryAvailability::Active|dto::SchemaCatalogEntryAvailability::Available)).map(|entry|view!{<option value=entry.id.0>{format!("{} · {} · {}",entry.package_id,entry.version,entry.generation)}</option>}).collect_view())}
        </select><button disabled=move||loading.get()||selected.get().is_empty()||!can_inspect on:click={let pin=pin.clone();move|_|{
            if state.disabled.get_untracked()||loading.get_untracked(){return;}
            let id=selected.get_untracked();if id.is_empty(){return;}let context=pin.clone();loading.set(true);state.error.set(None);
            spawn_local(async move {let result=context.client.get_schema_release(&id).await;if !context.current(generation){return;}loading.set(false);
                match result {
                    Ok(release)=>{
                        if let Err(message)=state.metadata.with_untracked(|m|m.can_pin(&release)){state.error.set(Some(message.into()));return;}
                        if release.entry.id.0!=id{state.error.set(Some("The server returned a different release.".into()));return;}
                        let result=state.metadata.try_update(|m|m.insert(Arc::new(release)));
                        match result {Some(Ok(()))=>state.draft.update(|d|{let id=dto::Id(id);if !d.schema_release_ids.contains(&id){d.schema_release_ids.push(id);}}),Some(Err(message))=>state.error.set(Some(message.into())),None=>{}}
                    }
                    Err(e) if e.unauthenticated()=>context.expired(),Err(e)=>state.error.set(Some(e.message().into())),
                }
            });
        }}>"Pin selected release"</button></div></Show>
        <div class="toolbar"><button class="secondary" disabled=move||!can_discover||available.get().is_none() on:click=move|_|{cursor.set(None);refresh.update(|n|*n+=1);}>"Refresh available releases"</button>
            <button class="quiet" disabled=move||!available.with(|p|matches!(p,Some(Ok(p)) if p.page.has_more)) on:click=move|_|{if let Some(Ok(page))=available.get_untracked() && let Nullable::Value(next)=page.page.next_cursor{cursor.set(Some(next));}}>"More releases"</button>
        </div>
        {move||available.get().and_then(Result::err).map(|error|view!{<p class="error" role="alert">{error.message().to_owned()}" Existing release pins are unchanged."</p>})}
        <Show when=move||loading.get()><p role="status">"Loading pinned definitions…"</p></Show>
    </section>}
}
