use crate::processes::Metadata;
use crate::{browser, processes};
use leptos::prelude::*;
use openmis_contracts::dto;
#[derive(Clone, Copy)]
pub struct WorkflowState {
    pub draft: RwSignal<dto::ProcessDraftRequest>,
    pub metadata: RwSignal<Metadata>,
    pub selected: RwSignal<Option<String>>,
    pub disabled: Signal<bool>,
    pub error: RwSignal<Option<String>>,
}
impl WorkflowState {
    pub fn node(self) -> Option<dto::ProcessStep> {
        self.draft.with(|d| {
            d.steps
                .iter()
                .find(|n| Some(&n.id.0) == self.selected.get().as_ref())
                .cloned()
        })
    }
    pub fn update_node(self, f: impl FnOnce(&mut dto::ProcessStep)) {
        if self.disabled.get_untracked() {
            return;
        }
        let id = self.selected.get_untracked();
        self.draft.update(|d| {
            if let Some(n) = d.steps.iter_mut().find(|n| Some(&n.id.0) == id.as_ref()) {
                f(n)
            }
        });
    }
}

mod bindings;
mod node;

#[component]
pub(crate) fn Workflow(state: WorkflowState) -> impl IntoView {
    view! {<section class="workflow" aria-label="Workflow"><div class="status-heading"><h2>"Workflow"</h2><button class="secondary" disabled=move||state.disabled.get()||state.draft.with(|d|d.steps.len()>=512) on:click=move|_|{
        if state.disabled.get_untracked(){return;}
        match browser::random_key(){Ok(id)=>{state.draft.update(|d|d.steps.push(processes::node(id.clone())));state.selected.set(Some(id));},Err(e)=>state.error.set(Some(e.message().into()))}
    }>"Add workflow node"</button></div><p>"Describe steps, responsibilities, predecessors and the metadata each node consumes or produces."</p>
        <div class="workflow-layout"><nav class="panel workflow-nodes" aria-label="Workflow nodes"><ol>
            <For each=move||state.draft.with(|d|d.steps.iter().map(|s|s.id.0.clone()).collect::<Vec<_>>()) key=|id|id.clone() children=move|id|{
                let selected=id.clone();let title=id.clone();let summary=id.clone();
                view!{<li><button class="quiet" aria-pressed=move||state.selected.get().as_deref()==Some(id.as_str()) on:click=move|_|state.selected.set(Some(selected.clone()))>{move||state.draft.with(|d|d.steps.iter().find(|s|s.id.0==title).map(|s|s.title.clone()).unwrap_or_default())}</button>
                    <p class="muted">{move||state.draft.with(|d|d.steps.iter().find(|s|s.id.0==summary).map(|s|if s.depends_on.is_empty(){"Starting node".into()}else{format!("After: {}",s.depends_on.iter().map(|id|d.steps.iter().find(|n|n.id==*id).map(|n|n.title.as_str()).unwrap_or(&id.0)).collect::<Vec<_>>().join(", "))}).unwrap_or_default())}</p></li>}
            }/>
        </ol><Show when=move||state.draft.with(|d|d.steps.is_empty())><p>"Add a node to begin defining the workflow."</p></Show></nav>
        {move||state.selected.get().map(|id|view!{<node::Node state=state id=id/>})}
        </div>
    </section>}
}
