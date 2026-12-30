use crate::{
    app::Context,
    forms::{
        fields::FieldControl,
        model::Input,
        save::{Draft, Feedback, Save},
    },
    pages::workspace::PlacementPicker,
    records,
    state::ReadySession,
};
use leptos::prelude::*;
use openmis_contracts::dto;
use std::collections::BTreeMap;
#[component]
pub(crate) fn Editor(
    initial: Draft,
    ready: ReadySession,
    context: Context,
    generation: u64,
    #[prop(optional)] reconcile: Option<Callback<Draft>>,
    #[prop(optional)] denied: Option<Callback<()>>,
) -> impl IntoView {
    let editing = initial.original.is_some();
    let code = RwSignal::new(initial.code.clone());
    let placement = RwSignal::new(initial.placement.clone());
    let inputs: BTreeMap<String, RwSignal<Input>> = initial
        .inputs
        .iter()
        .map(|(key, value)| (key.clone(), RwSignal::new(value.clone())))
        .collect();
    let inputs = StoredValue::new(inputs);
    let saved = RwSignal::new(None::<dto::Entity>);
    let save = Save::new(move |record| saved.set(Some(record)));
    let fields = save.fields;
    let readonly = !ready.supports(if editing {
        "update_entity"
    } else {
        "create_entity"
    }) || ready.capabilities.write_mode != dto::CapabilitiesWriteMode::Enabled;
    let locked = save.clone();
    let problem = save.receipt.problem;
    let conflict = Signal::derive(move || {
        editing
            && problem.with(|p| {
                p.as_ref()
                    .is_some_and(|p| matches!(p.status.as_u64(), Some(409 | 412)))
            })
    });
    let disabled = Signal::derive(move || {
        readonly || locked.locked() || saved.get().is_some() || conflict.get()
    });
    let model = initial.model.clone();
    let initial = StoredValue::new(initial);
    let current = move || {
        let mut draft = initial.get_value();
        draft.code = code.get_untracked();
        draft.placement = placement.get_untracked();
        draft.inputs = inputs.with_value(|map| {
            map.iter()
                .map(|(key, input)| (key.clone(), input.get_untracked()))
                .collect()
        });
        draft
    };
    let pending = save.clone();
    Effect::new(move || {
        if problem.with(|p| {
            p.as_ref()
                .is_some_and(|p| matches!(p.status.as_u64(), Some(403 | 404)))
        }) {
            if !pending.locked()
                && let Some(reconcile) = reconcile
            {
                reconcile.run(current());
            } else if let Some(denied) = denied {
                denied.run(());
            }
        }
    });
    let submit = save.clone();
    let submission_context = context.clone();
    let can_guide = ready
        .capabilities
        .features
        .iter()
        .any(|f| f == "process_submission_context/1");
    let form_context = StoredValue::new(context.clone());
    let generated = model.generated_code;
    let mut previous_section = None;
    let dirty = Signal::derive(move || {
        saved.get().is_none()
            && initial.with_value(|d| {
                d.code != code.get()
                    || d.placement != placement.get()
                    || inputs.with_value(|map| {
                        map.iter()
                            .any(|(key, input)| d.inputs.get(key) != Some(&input.get()))
                    })
            })
    });
    view! {<section class="panel record-editor"><h2>{model.label.clone()}</h2>
        <p>"Required fields are marked. Your permissions and the current definitions are checked when saving."</p>
        {readonly.then(||view!{<p class="notice">"This record is currently read only."</p>})}
        <form novalidate on:submit=move|event|{
            event.prevent_default();if disabled.get_untracked(){return;}
            submit.submit(submission_context.clone(),generation,current(),can_guide);
        }><fieldset disabled=move||disabled.get()><div class="record-field"><label for="record-code">"Record code"</label><input id="record-code" readonly=editing||generated disabled=move||disabled.get() prop:value=move||code.get() on:input=move|e|code.set(event_target_value(&e)) aria-describedby="record-code-help" aria-invalid=move||fields.with(|e|e.contains_key("_code"))/><p id="record-code-help" class="muted">{if editing{"The record code is fixed."}else if generated{"The server generates this identifier when the record is saved."}else{"Enter a code for the new record."}}</p></div>
            <PlacementPicker options=model.placements.clone() value=placement disabled=disabled context=context.clone() generation=generation/>
            {model.fields.iter().filter(|field|field.visible).map(|field|{
                let section=if field.section!=previous_section {field.section.clone()}else{None};previous_section=field.section.clone();
                let code=field.code.clone();let input=inputs.with_value(|map|map[&code]);let error=Signal::derive(move||fields.with(|errors|errors.get(&code).cloned()));
                view!{<section class="record-section">{section.as_ref().filter(|s|!s.is_empty()).map(|s|view!{<h3>{s.clone()}</h3>})}<FieldControl field=field.clone() input=input disabled=disabled error=error context=form_context.get_value() generation=generation editing=editing/></section>}
            }).collect_view()}
            <button type="submit" disabled=move||disabled.get()>"Save record"</button>
        </fieldset></form>
        <Feedback form=save model=model context=context generation=generation dirty=dirty/>
        {reconcile.map(|reload|view!{<Show when=move||conflict.get()><p>"The record changed. Reload it and choose which inputs to keep before saving again."</p><button class="secondary" on:click=move|_|reload.run(current())>"Reload and compare"</button></Show>})}
        {move||saved.get().map(|record|view!{<div class="toolbar"><a class="button" href=records::link(&record.kind,&record.id.0)>"View saved record"</a><a href=records::edit_link(&record.kind,&record.id.0)>"Continue editing"</a></div>})}
    </section>}
}
