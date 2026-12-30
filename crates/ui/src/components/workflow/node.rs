use super::{WorkflowState, bindings, processes};
use leptos::prelude::*;
use openmis_contracts::dto;

#[component]
pub(super) fn Node(state: WorkflowState, id: String) -> impl IntoView {
    let role = RwSignal::new(String::new());
    let predecessor = RwSignal::new(String::new());
    let remove = id.clone();
    view! {<section class="panel workflow-node" aria-label="Selected workflow node"><h3>"Workflow node"</h3><p class="record-id">{id}</p><fieldset disabled=move||state.disabled.get()><div class="management-form">
        <label for="node-title">"Node title"</label><input id="node-title" maxlength="512" prop:value=move||state.node().map(|n|n.title).unwrap_or_default() on:input=move|event|state.update_node(|n|n.title=event_target_value(&event))/>
        <label for="node-instructions">"Instructions"</label><textarea id="node-instructions" maxlength="65536" prop:value=move||state.node().map(|n|n.instructions).unwrap_or_default() on:input=move|event|state.update_node(|n|n.instructions=event_target_value(&event))></textarea>
        <label for="responsible-role">"Responsible role"</label><input id="responsible-role" maxlength="512" prop:value=move||role.get() on:input=move|event|role.set(event_target_value(&event))/>
        <button class="secondary" disabled=move||role.get().trim().is_empty()||state.node().is_some_and(|n|n.responsible_roles.len()>=64) on:click=move|_|{let value=role.get_untracked().trim().to_owned();if !value.is_empty(){state.update_node(|n|if !n.responsible_roles.contains(&value){n.responsible_roles.push(value)});role.set(String::new());}}>"Add role"</button>
        <p class="muted">"Responsibilities describe this workflow; they do not grant access."</p>
        <ul class="binding-list">{move||state.node().map(|n|n.responsible_roles.into_iter().map(|role|{let remove=role.clone();view!{<li><span>{role.clone()}</span><button class="quiet" aria-label=format!("Remove role {role}") on:click=move|_|state.update_node(|n|n.responsible_roles.retain(|r|r!=&remove))>"Remove"</button></li>}}).collect_view())}</ul>
        <label for="predecessor">"Predecessor node"</label><select id="predecessor" prop:value=move||predecessor.get() on:change=move|event|predecessor.set(event_target_value(&event))><option value="">"Select a predecessor"</option>
            {move||{let selected=state.selected.get();state.draft.with(|d|d.steps.iter().filter(|n|Some(&n.id.0)!=selected.as_ref()).map(|n|view!{<option value=n.id.0.clone() disabled=!selected.as_ref().is_some_and(|id|processes::can_depend(&d.steps,id,&n.id.0))>{n.title.clone()}</option>}).collect_view())}}
        </select><button class="secondary" disabled=move||predecessor.get().is_empty() on:click=move|_|{
            let id=predecessor.get_untracked();let selected=state.selected.get_untracked();
            if selected.as_ref().is_some_and(|node|state.draft.with_untracked(|d|processes::can_depend(&d.steps,node,&id))){state.update_node(|n|{let id=dto::Id(id);if !n.depends_on.contains(&id){n.depends_on.push(id);}});predecessor.set(String::new());}
        }>"Add predecessor"</button><p class="muted">"Choices that would create a cycle are unavailable."</p>
        <ul class="binding-list">{move||state.node().map(|n|n.depends_on.into_iter().map(|id|{let remove=id.clone();let label=state.draft.with(|d|d.steps.iter().find(|n|n.id==id).map(|n|n.title.clone()).unwrap_or(id.0));view!{<li><span>{label.clone()}</span><button class="quiet" aria-label=format!("Remove predecessor {label}") on:click=move|_|state.update_node(|n|n.depends_on.retain(|id|id!=&remove))>"Remove"</button></li>}}).collect_view())}</ul>
    </div></fieldset>
        <bindings::Bindings state=state/>
        <button class="danger-outline" disabled=move||state.disabled.get() on:click=move|_|{state.draft.update(|d|processes::remove_node(d,&remove));state.selected.set(state.draft.with_untracked(|d|d.steps.first().map(|n|n.id.0.clone())));}>"Remove node and connections"</button>
    </section>}
}
