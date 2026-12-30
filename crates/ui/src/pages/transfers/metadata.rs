//! Dataset registration uses the same canonical metadata forms as record editing.
use crate::{
    app::Context,
    components::load::Load,
    forms::{
        fields::FieldControl,
        save::{Draft, FieldErrors},
    },
    state::ReadySession,
};
use leptos::prelude::*;
use openmis_contracts::{dto, values::Nullable};
use std::collections::BTreeMap;
#[component]
pub(super) fn Metadata(
    owner: dto::EntityRef,
    context: Context,
    generation: u64,
    ready: ReadySession,
    target: RwSignal<Option<dto::TransferTarget>>,
    locked: Signal<bool>,
) -> impl IntoView {
    let selected = RwSignal::new(None::<String>);
    let typed = RwSignal::new(String::new());
    let cursor = RwSignal::new(None::<String>);
    let guidance = RwSignal::new(None::<dto::ProcessSubmissionContext>);
    let types = Load::<dto::TypePage>::new();
    let data = types.data;
    let loading = context.clone();
    Effect::new(move || {
        let cursor = cursor.get();
        let client = loading.client.clone();
        types.fetch(loading.clone(), generation, async move {
            client
                .list_entity_types(&dto::EntityKind::Datasets, cursor.as_deref())
                .await
        });
    });
    let form = Load::<Draft>::new();
    let draft = form.data;
    let loading = context.clone();
    Effect::new(move || {
        let code = selected.get();
        let guidance = guidance.get();
        target.set(None);
        if let Some(code) = code {
            form.fetch(
                loading.clone(),
                generation,
                crate::pages::record_new::load::guided_form(
                    loading.client.clone(),
                    dto::EntityKind::Datasets,
                    code,
                    None,
                    guidance,
                ),
            );
        }
    });
    let guided = ready
        .capabilities
        .features
        .iter()
        .any(|f| f == "process_submission_context/1");
    view! {<section class="panel"><h2>"Dataset metadata"</h2><p>"Choose the dataset type, fill its metadata fields, and confirm before selecting files."</p>
        <fieldset disabled=move||locked.get()>
            {guided.then(||view!{<crate::forms::process_binding::ProcessBinding generation=generation kind=dto::EntityKind::Datasets type_code=Signal::derive(move||selected.get()) selected=guidance on_select=Callback::new(move|chosen:Option<dto::ProcessSubmissionContext>|{if let Some(c)=&chosen{selected.set(Some(c.binding.type_code.clone()));}guidance.set(chosen);})/>})}
            <form on:submit=move|e|{e.prevent_default();if !locked.get_untracked(){selected.set(Some(typed.get_untracked()));}}><label for="transfer-type">"Exact dataset type code"</label><input id="transfer-type" prop:value=move||typed.get() on:input=move|e|typed.set(event_target_value(&e))/><button disabled=move||typed.get().is_empty()>"Load dataset metadata"</button></form>
            <details><summary>"Browse available dataset types"</summary>{move||match data.get(){None=>view!{<p role="status">"Loading types…"</p>}.into_any(),Some(Err(e))=>view!{<p role="alert">{e.message().to_owned()}</p>}.into_any(),Some(Ok(page))=>{let next=match &page.page.next_cursor{Nullable::Value(c)=>Some(c.clone()),Nullable::Null=>None};view!{<ul>{page.items.iter().map(|t|{let code=t.code.clone();view!{<li><button class="secondary" on:click=move|_|selected.set(Some(code.clone()))>{format!("{} · {}",t.label,t.code)}</button></li>}}).collect_view()}</ul><button class="secondary" disabled=next.is_none() on:click=move|_|cursor.set(next.clone())>"Next dataset types"</button>}.into_any()}}}</details>
            {move||match draft.get(){None=>().into_any(),Some(Err(e))=>view!{<p role="alert">{e.message().to_owned()}</p>}.into_any(),Some(Ok(draft))=>view!{<Editor initial=(*draft).clone() owner=owner.clone() context=context.clone() generation=generation guided=guided target=target locked=locked/>}.into_any()}}
        </fieldset>
    </section>}
}
#[component]
fn Editor(
    initial: Draft,
    owner: dto::EntityRef,
    context: Context,
    generation: u64,
    guided: bool,
    target: RwSignal<Option<dto::TransferTarget>>,
    locked: Signal<bool>,
) -> impl IntoView {
    let inputs = StoredValue::new(
        initial
            .inputs
            .iter()
            .map(|(key, value)| (key.clone(), RwSignal::new(value.clone())))
            .collect::<BTreeMap<_, _>>(),
    );
    let errors = RwSignal::new(FieldErrors::new());
    let draft = StoredValue::new(initial.clone());
    Effect::new(move || {
        inputs.with_value(|map| {
            for input in map.values() {
                let _ = input.get();
            }
        });
        target.set(None);
    });
    view! {<h3>{initial.model.label.clone()}</h3><form novalidate on:submit=move|e|{e.prevent_default();if locked.get_untracked(){return;}let mut value=draft.get_value();value.inputs=inputs.with_value(|map|map.iter().map(|(code,input)|(code.clone(),input.get_untracked())).collect());match value.registration_target(owner.clone(),guided){Ok(value)=>{errors.set(FieldErrors::new());target.set(Some(value));},Err(e)=>{errors.set(e);leptos::task::spawn_local(async {let _=crate::browser::delay(0).await;let _=crate::browser::focus("transfer-metadata-errors");});}}}>
        <div id="transfer-metadata-errors" tabindex="-1" role="alert">{move||errors.with(|errors|errors.values().map(|s|view!{<p>{s.clone()}</p>}).collect_view())}</div>
        {initial.model.fields.iter().filter(|f|f.visible).map(|field|{let code=field.code.clone();let input=inputs.with_value(|map|map[&code]);let error=Signal::derive(move||errors.with(|e|e.get(&code).cloned()));view!{<FieldControl field=field.clone() input=input disabled=locked error=error context=context.clone() generation=generation editing=false/>}}).collect_view()}
        <button>"Confirm dataset metadata"</button><p role="status">{move||target.get().map(|_|"Dataset metadata confirmed. The server will generate the dataset identifier during publication.")}</p>
    </form>}
}
