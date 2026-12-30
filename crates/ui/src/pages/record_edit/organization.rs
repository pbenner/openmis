use crate::{
    app::Context,
    components::receipt::{Feedback, Receipt},
    forms::{reconcile_workspace::WorkspaceDraft, save::Intent},
    pages::workspace::PlacementPicker,
    records,
    state::ReadySession,
};
use leptos::prelude::*;
use openmis_contracts::{
    dto,
    values::{Nullable, Presence},
};
#[component]
pub(super) fn Organization(
    initial: WorkspaceDraft,
    ready: ReadySession,
    context: Context,
    generation: u64,
    reconcile: Callback<WorkspaceDraft>,
    denied: Callback<()>,
) -> impl IntoView {
    let description = if initial.description.is_missing() {
        &initial.original.description
    } else {
        &initial.description
    };
    let text = RwSignal::new(match description {
        Presence::Present(Nullable::Value(t)) => t.clone(),
        _ => String::new(),
    });
    let changed = RwSignal::new(!initial.description.is_missing());
    let unset = RwSignal::new(matches!(description, Presence::Present(Nullable::Null)));
    let placement = RwSignal::new(initial.placement.clone());
    let saved = RwSignal::new(None::<dto::Entity>);
    let receipt = Receipt::<Intent>::new(move |record| saved.set(Some(record)));
    let problem = receipt.problem;
    let conflict = Signal::derive(move || {
        problem.with(|p| {
            p.as_ref()
                .is_some_and(|p| matches!(p.status.as_u64(), Some(409 | 412)))
        })
    });
    let readonly = ready.capabilities.write_mode != dto::CapabilitiesWriteMode::Enabled
        || !ready.supports("update_entity");
    let locked = receipt.clone();
    let disabled = Signal::derive(move || {
        readonly || locked.locked() || saved.get().is_some() || conflict.get()
    });
    let initial = StoredValue::new(initial);
    let current = move || {
        let mut draft = initial.get_value();
        draft.description = if changed.get_untracked() {
            Presence::Present(if unset.get_untracked() {
                Nullable::Null
            } else {
                Nullable::Value(text.get_untracked())
            })
        } else {
            Presence::Missing
        };
        draft.placement = placement.get_untracked();
        draft
    };
    let pending = receipt.clone();
    Effect::new(move || {
        if problem.with(|p| {
            p.as_ref()
                .is_some_and(|p| matches!(p.status.as_u64(), Some(403 | 404)))
        }) {
            if pending.locked() {
                denied.run(());
            } else {
                reconcile.run(current());
            }
        }
    });
    let submit = receipt.clone();
    let submit_context = context.clone();
    let error = receipt.error;
    view! {<section class="panel"><h2>{initial.with_value(|d|d.original.code.clone())}</h2><form on:submit=move|e|{e.prevent_default();if disabled.get_untracked(){return;}
        match current().intent(){Ok(intent)=>submit.submit(submit_context.clone(),generation,intent),Err(e)=>error.set(Some(e.into()))}
    }><fieldset disabled=move||disabled.get()><label for="organization-description">"Description"</label><textarea id="organization-description" disabled=move||disabled.get()||unset.get() prop:value=move||text.get() on:input=move|e|{text.set(event_target_value(&e));changed.set(true);}></textarea>
    <label for="organization-unset"><input id="organization-unset" type="checkbox" prop:checked=move||unset.get() on:change=move|e|{unset.set(event_target_checked(&e));changed.set(true);}/>"Unset description"</label>
    {initial.with_value(|d|d.original.kind==dto::EntityKind::Projects).then(||view!{<PlacementPicker options=vec![dto::PlacementKind::Space] value=placement disabled=disabled context=context.clone() generation=generation/>})}
    <button type="submit" disabled=move||disabled.get()>"Save workspace"</button></fieldset></form>
    <Feedback form=receipt context=context generation=generation dirty=Signal::derive(move||saved.get().is_none()&&(changed.get()||placement.get()!=initial.with_value(|d|d.placement.clone())))/>
    <Show when=move||conflict.get()><p>"The workspace changed. Reload and compare before saving again."</p><button class="secondary" on:click=move|_|reconcile.run(current())>"Reload and compare"</button></Show>
    {move||saved.get().map(|record|view!{<a class="button" href=records::link(&record.kind,&record.id.0)>"View saved workspace"</a>})}</section>}
}
