use crate::forms::reconcile_workspace::{WorkspaceDraft, WorkspaceReview};
use crate::{
    app::Context, components::load::Load, forms::save::Draft, records, state::ReadySession,
    transport::UiError,
};
use leptos::prelude::*;
use openmis_contracts::{
    dto,
    values::{Nullable, Presence},
};
mod organization;
mod reload;
#[derive(Clone)]
enum Loaded {
    Research(Box<Draft>),
    Organization(Box<WorkspaceDraft>),
    Reconciliation(Box<crate::forms::reconcile::Review>),
    WorkspaceReconciliation(Box<WorkspaceReview>),
    RetryResearch(Box<Draft>, UiError),
    RetryWorkspace(Box<WorkspaceDraft>, UiError),
}
#[component]
pub fn EditRecord(kind: dto::EntityKind, id: String, ready: ReadySession) -> impl IntoView {
    let context = use_context::<Context>().expect("application context");
    let generation = context.generation();
    let guidance = RwSignal::new(None::<dto::ProcessSubmissionContext>);
    let can_guide = ready
        .capabilities
        .features
        .iter()
        .any(|f| f == "process_submission_context/1")
        && !matches!(kind, dto::EntityKind::Spaces | dto::EntityKind::Projects);
    let picker_kind = kind.clone();
    let load = Load::<Loaded>::new();
    let data = load.data;
    let type_code = Signal::derive(move || {
        data.with(|d| match d {
            Some(Ok(d)) => match d.as_ref() {
                Loaded::Research(d) => Some(d.model.type_code.clone()),
                _ => None,
            },
            _ => None,
        })
    });
    let refresh = RwSignal::new(0_u64);
    let loading = context.clone();
    let loading_id = id.clone();
    let loading_kind = kind.clone();
    let reloading = load.clone();
    let reload_context = context.clone();
    let reconcile = Callback::new(move |local: Draft| {
        let client = reload_context.client.clone();
        reloading.fetch(
            reload_context.clone(),
            generation,
            reload::research(client, local),
        );
    });
    let replacing = load.clone();
    let reviewed =
        Callback::new(move |draft: Draft| replacing.replace(Ok(Loaded::Research(Box::new(draft)))));
    let replacing = load.clone();
    let workspace_reviewed = Callback::new(move |draft: WorkspaceDraft| {
        replacing.replace(Ok(Loaded::Organization(Box::new(draft))))
    });
    let reloading = load.clone();
    let reload_context = context.clone();
    let workspace_reconcile = Callback::new(move |local: WorkspaceDraft| {
        let client = reload_context.client.clone();
        reloading.fetch(
            reload_context.clone(),
            generation,
            reload::workspace(client, local),
        );
    });
    let clearing = load.clone();
    let denied = Callback::new(move |()| clearing.replace(Err(UiError::access_changed())));
    Effect::new(move || {
        let _ = refresh.get();
        let guided = guidance.get();
        let client = loading.client.clone();
        let id = loading_id.clone();
        let kind = loading_kind.clone();
        load.fetch(loading.clone(), generation, async move {
            let record = client.get_entity(&kind, &id).await?;
            if record.id.0 != id || record.kind != kind {
                return Err(UiError::Protocol);
            }
            if matches!(kind, dto::EntityKind::Spaces | dto::EntityKind::Projects) {
                return Ok(Loaded::Organization(Box::new(WorkspaceDraft::new(record))));
            }
            let code = match &record.type_code {
                Presence::Present(Nullable::Value(code)) => code.clone(),
                _ => return Err(UiError::Protocol),
            };
            super::record_new::load::guided_form(client, kind, code, Some(record), guided)
                .await
                .map(|draft| Loaded::Research(Box::new(draft)))
        });
    });
    view! {<a class="back-link" href=records::link(&kind,&id)>"← Record details"</a><div class="page-heading"><h1>"Edit record"</h1></div>
        {can_guide.then(||view!{<Show when=move||type_code.get().is_some()><crate::forms::process_binding::ProcessBinding generation=generation kind=picker_kind.clone() type_code=Signal::derive(move||type_code.get()) selected=guidance on_select=Callback::new(move|chosen|guidance.set(chosen))/></Show>})}
        {move||match data.get(){None=>view!{<p role="status">"Loading record and metadata fields…"</p>}.into_any(),Some(Err(e))=>view!{<p class="error" role="alert">{e.message().to_owned()}</p><a href="/operations">"Inspect Operations"</a><button class="secondary" on:click=move|_|refresh.update(|n|*n+=1)>"Reload record"</button>}.into_any(),Some(Ok(loaded))=>match loaded.as_ref(){Loaded::Research(draft)=>view!{<super::record_new::editor::Editor initial=(**draft).clone() ready=ready.clone() context=context.clone() generation=generation reconcile=reconcile denied=denied/>}.into_any(),Loaded::Organization(record)=>view!{<organization::Organization initial=(**record).clone() ready=ready.clone() context=context.clone() generation=generation reconcile=workspace_reconcile denied=denied/>}.into_any(),Loaded::Reconciliation(review)=>view!{<crate::forms::reconcile_view::Reconciliation review=(**review).clone() completed=reviewed/>}.into_any(),Loaded::WorkspaceReconciliation(review)=>view!{<crate::forms::reconcile_view::WorkspaceReconciliation review=(**review).clone() completed=workspace_reviewed/>}.into_any(),Loaded::RetryResearch(local,e)=>{let local=(**local).clone();view!{<RetryComparison error=e.clone() retry=Callback::new(move|()|reconcile.run(local.clone())) discard=Callback::new(move|()|refresh.update(|n|*n+=1))/>}.into_any()},Loaded::RetryWorkspace(local,e)=>{let local=(**local).clone();view!{<RetryComparison error=e.clone() retry=Callback::new(move|()|workspace_reconcile.run(local.clone())) discard=Callback::new(move|()|refresh.update(|n|*n+=1))/>}.into_any()}}}}
    }
}

#[component]
fn RetryComparison(error: UiError, retry: Callback<()>, discard: Callback<()>) -> impl IntoView {
    view! {<section class="panel"><p role="alert" class="error">{error.message().to_owned()}</p><p>"The latest access and definitions could not be verified. Your inputs are held in memory and hidden until verification succeeds."</p><button on:click=move|_|retry.run(())>"Retry reload and comparison"</button><button class="secondary" on:click=move|_|discard.run(())>"Discard inputs and reload"</button></section>}
}
