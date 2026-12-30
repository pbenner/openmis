use super::WorkflowState;
use leptos::prelude::*;
use openmis_contracts::dto;

fn key<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_string(value).expect("serializable contract reference")
}
fn bound_types(node: &dto::ProcessStep) -> Vec<dto::ProcessTypeRef> {
    let mut types = vec![];
    for r in node
        .inputs
        .iter()
        .chain(&node.outputs)
        .chain(node.required_properties.iter().map(|p| &p.r#type))
    {
        if !types.contains(r) {
            types.push(r.clone());
        }
    }
    types
}
#[component]
pub(super) fn Bindings(state: WorkflowState) -> impl IntoView {
    let search = RwSignal::new(String::new());
    let chosen = RwSignal::new(String::new());
    let ids = Memo::new(move |_| state.draft.with(|d| d.schema_release_ids.clone()));
    let choices = Memo::new(move |_| {
        state
            .metadata
            .with(|m| m.choices(&ids.get(), &search.get()))
    });
    let selected = Memo::new(move |_| {
        choices.with(|options| {
            options
                .iter()
                .find(|o| key(&o.binding) == chosen.get())
                .map(|o| o.binding.clone())
        })
    });
    let types = Memo::new(move |_| state.node().as_ref().map(bound_types).unwrap_or_default());
    view! {<section class="node-metadata" aria-label="Node metadata bindings"><h3>"Metadata bindings"</h3><p class="muted">"Use types from the pinned releases. Source constraints remain in force; this process can require additional existing fields."</p>
        <fieldset disabled=move||state.disabled.get()><div class="management-form"><label for="type-search">"Type search"</label><input id="type-search" type="search" maxlength="256" prop:value=move||search.get() on:input=move|e|{search.set(event_target_value(&e));chosen.set(String::new());}/>
            <label for="metadata-type">"Metadata type"</label><select id="metadata-type" prop:value=move||chosen.get() on:change=move|e|chosen.set(event_target_value(&e))><option value="">"Select a type"</option>
                {move||choices.get().into_iter().take(100).map(|c|view!{<option value=key(&c.binding)>{c.label}</option>}).collect_view()}
            </select><p class="muted" role="status">{move||format!("{} matching types. At most 100 are shown; search to narrow the choices.",choices.with(|c|c.len()))}</p>
            <div class="toolbar"><button class="secondary" disabled=move||selected.get().is_none() on:click=move|_|{if let Some(binding)=selected.get_untracked(){state.update_node(|n|if !n.inputs.contains(&binding){n.inputs.push(binding)});}}>"Add input"</button><button class="secondary" disabled=move||selected.get().is_none() on:click=move|_|{if let Some(binding)=selected.get_untracked(){state.update_node(|n|if !n.outputs.contains(&binding){n.outputs.push(binding)});}}>"Add output"</button></div>
        </div></fieldset>
        <div class="binding-groups"><TypeBindings state=state input=true/><TypeBindings state=state input=false/></div>
        <AdditionalRequirements state=state/>
        <Show when=move||types.with(|t|t.is_empty())><p class="notice">"This node has no metadata bindings."</p></Show>
        <For each=move||types.get() key=key children=move|binding|view!{<RequiredProperties state=state binding=binding/>}/>
    </section>}
}
#[component]
fn TypeBindings(state: WorkflowState, input: bool) -> impl IntoView {
    view! {<section><h4>{if input{"Inputs"}else{"Outputs"}}</h4><ul class="binding-list">
        {move||state.node().map(|n|(if input{n.inputs}else{n.outputs}).into_iter().map(|binding|{let remove=binding.clone();view!{<li><span>{format!("{} · {:?}",binding.type_code,binding.kind)}<ReleaseReference state=state id=binding.schema_release_id.0.clone()/></span><button class="quiet" disabled=move||state.disabled.get() aria-label=format!("Remove {} {}",if input{"input"}else{"output"},binding.type_code) on:click=move|_|state.update_node(|n|{let bindings=if input{&mut n.inputs}else{&mut n.outputs};bindings.retain(|r|r!=&remove);})>"Remove"</button></li>}}).collect_view())}
    </ul></section>}
}
#[component]
fn ReleaseReference(state: WorkflowState, id: String) -> impl IntoView {
    let href = crate::catalog::release_link(&id);
    view! {<a class="record-id" href=href target="_blank" rel="noopener">{move||state.metadata.with(|m|m.get(&id).map(|c|format!("{} · {} · {}",c.release.entry.package_id,c.release.entry.generation,c.release.entry.version)).unwrap_or_else(||id.clone()))}</a>}
}
/// Show the stored references even if a pending proposal or unavailable artifact
/// prevents resolution. An unresolved binding must never disappear from an edit.
#[component]
fn AdditionalRequirements(state: WorkflowState) -> impl IntoView {
    view! {<section><h4>"Additional required fields"</h4><p class="muted">"These explicit bindings belong to this process. They remain visible even when their definitions cannot be resolved."</p><ul class="binding-list">
        {move||state.node().map(|n|n.required_properties.into_iter().map(|binding|{let remove=binding.clone();view!{<li><span>{format!("{} · {} · {:?}",binding.property_code,binding.r#type.type_code,binding.r#type.kind)}<ReleaseReference state=state id=binding.r#type.schema_release_id.0.clone()/></span><button class="quiet" disabled=move||state.disabled.get() aria-label=format!("Remove requirement {}",binding.property_code) on:click=move|_|state.update_node(|n|n.required_properties.retain(|p|p!=&remove))>"Remove"</button></li>}}).collect_view())}
    </ul></section>}
}
#[component]
fn RequiredProperties(state: WorkflowState, binding: dto::ProcessTypeRef) -> impl IntoView {
    let title = binding.type_code.clone();
    let release = binding.schema_release_id.0.clone();
    let rows = Memo::new(move |_| state.metadata.with(|m| m.properties(&binding)));
    view! {<section class="required-fields"><h4>{format!("Fields for {title}")}</h4><a href=crate::catalog::release_link(&release) target="_blank" rel="noopener">"Inspect pinned metadata model"</a>
        {move||match rows.get(){Err(message)=>view!{<p class="error" role="alert">{message}</p>}.into_any(),Ok(rows)=>view!{<ul class="field-requirements">{rows.into_iter().map(|row|{
            let field=row.reference.clone();let selected=row.reference.clone();let code=row.reference.property_code.clone();
            let input_id=format!("required-{}",percent_encoding::utf8_percent_encode(&key(&field),percent_encoding::NON_ALPHANUMERIC));
            view!{<li><label for=input_id.clone()><input id=input_id.clone() type="checkbox" aria-label=format!("Require {code}") disabled=move||state.disabled.get()||row.source_required prop:checked=move||row.source_required||state.node().is_some_and(|n|n.required_properties.contains(&selected)) on:change=move|e|{let checked=event_target_checked(&e);state.update_node(|n|{if checked{if !n.required_properties.contains(&field){n.required_properties.push(field.clone());}}else{n.required_properties.retain(|p|p!=&field);}});}/><span><strong>{code}</strong>{format!(" · {} · {}",row.label,row.data_type)}<span class="muted">{if row.source_required{" · Required by source"}else{" · Optional in source"}}{if row.hidden{" · Hidden in source edit form"}else{""}}</span></span></label></li>}
        }).collect_view()}</ul>}.into_any()}}
    </section>}
}
