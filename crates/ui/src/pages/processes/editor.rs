use super::{metadata, save};
use crate::components::workflow::WorkflowState;
use crate::{
    app::Context,
    browser,
    processes::{self, Metadata},
    state::ReadySession,
};
use leptos::prelude::*;
use openmis_contracts::dto;

#[component]
pub(super) fn Editor(
    initial: Option<dto::ProcessDefinition>,
    readonly: bool,
    ready: ReadySession,
    context: Context,
    generation: u64,
) -> impl IntoView {
    let draft = RwSignal::new(
        initial
            .as_ref()
            .map(processes::draft)
            .unwrap_or_else(processes::empty),
    );
    let record = RwSignal::new(initial);
    let save = save::Save::new(record);
    let locked = save.clone();
    let create = ready.supports("create_process");
    let update = ready.supports("update_process");
    let history = ready.supports("get_process_revision");
    let publish_supported = ready.supports("publish_process");
    let historical = readonly;
    let readonly = Signal::derive(move || {
        historical || record.with(|r| if r.is_some() { !update } else { !create })
    });
    let disabled = Signal::derive(move || readonly.get() || locked.locked());
    let state = WorkflowState {
        draft,
        metadata: RwSignal::new(Metadata::default()),
        selected: RwSignal::new(draft.with_untracked(|d| d.steps.first().map(|s| s.id.0.clone()))),
        disabled,
        error: RwSignal::new(None),
    };
    let loading = RwSignal::new(false);
    let revision = RwSignal::new(String::new());
    let load_error = state.error;
    let submit = save.clone();
    let publish = save.clone();
    let submit_context = context.clone();
    let publish_context = context.clone();
    let saved = save.clone();
    let can_save = Signal::derive(move || {
        !disabled.get()
            && !loading.get()
            && draft.with(|d| {
                d.schema_release_ids
                    .iter()
                    .all(|id| state.metadata.with(|m| m.get(&id.0).is_some()))
            })
    });
    let can_publish = Signal::derive(move || {
        can_save.get()
            && record.with(|r| draft.with(|d| processes::publication_ready(r.as_ref(), d)))
    });
    let dirty = Signal::derive(move || {
        record.with(|r| {
            draft.with(|d| {
                r.as_ref()
                    .map(processes::draft)
                    .unwrap_or_else(processes::empty)
                    != *d
            })
        })
    });
    view! {<div class="page-heading"><p class="eyebrow">"DATA MODEL"</p><h1>{move||record.with(|r|r.as_ref().map(|r|r.name.clone()).unwrap_or_else(||"New data model".into()))}</h1><p>"A process definition and its pinned metadata-model releases describe the workflow and the metadata connected to each node."</p></div>
        <Show when=move||readonly.get()><p class="notice">{if historical{"Historical revision — read only"}else{"Read-only access"}}</p></Show>
        {move||record.get().map(|r|{
            let saved=saved.clone();
            let current=processes::link(&r.id.0,None);let historical=processes::published_revision(&r).map(|rev|processes::link(&r.id.0,Some(rev)));
            view!{<section class="panel process-revision"><span class="status-pill">{processes::state_label(&r)}</span><p>{format!("Process definition revision: {}",r.revision.0)}</p><p class="record-id">{r.id.0.clone()}</p>
                <div class="toolbar"><a href=current target="_blank" rel="noopener">"Inspect latest in a new tab"</a>{historical.map(|href|view!{<a href=href target="_blank" rel="noopener">"Inspect published revision"</a>})}</div>
                {history.then(||{let id=r.id.0;view!{<div class="revision-picker"><label for="process-revision">"Revision to inspect"</label><input id="process-revision" maxlength="512" prop:value=move||revision.get() on:input=move|e|revision.set(event_target_value(&e))/><button class="secondary" disabled=move||saved.locked()||revision.get().is_empty() on:click=move|_|{if let Err(e)=browser::navigate(&processes::link(&id,Some(&revision.get_untracked()))){load_error.set(Some(e.message().into()));}}>"Inspect revision"</button></div>}})}
            </section>}
        })}
        <section class="panel process-editor"><h2>"Process definition"</h2><fieldset disabled=move||disabled.get()><div class="management-form">
            <label for="process-name">"Name"</label><input id="process-name" maxlength="512" prop:value=move||draft.with(|d|d.name.clone()) on:input=move|e|draft.update(|d|d.name=event_target_value(&e))/>
            <label for="process-purpose">"Purpose"</label><textarea id="process-purpose" maxlength="65536" prop:value=move||draft.with(|d|d.purpose.clone()) on:input=move|e|draft.update(|d|d.purpose=event_target_value(&e))></textarea>
            <label for="process-workspace-kind">"Workspace kind"</label><select id="process-workspace-kind" prop:value=move||draft.with(|d|if d.workspace.kind==dto::EntityKind::Projects{"projects"}else{"spaces"}) on:change=move|e|draft.update(|d|d.workspace.kind=if event_target_value(&e)=="projects"{dto::EntityKind::Projects}else{dto::EntityKind::Spaces})><option value="spaces">"Space"</option><option value="projects">"Project"</option></select>
            <label for="process-workspace">"Workspace identifier"</label><input id="process-workspace" maxlength="512" aria-describedby="workspace-help" prop:value=move||draft.with(|d|d.workspace.id.0.clone()) on:input=move|e|draft.update(|d|d.workspace.id.0=event_target_value(&e))/><p id="workspace-help" class="muted">"Use an existing space code or project identifier. Your workspace permissions are checked when saving."</p>
        </div></fieldset></section>
        <metadata::MetadataPanel state=state loading=loading context=context.clone() generation=generation can_discover=ready.supports("list_schema_catalog") can_inspect=ready.supports("get_schema_release")/>
        <crate::components::workflow::Workflow state=state/>
        {move||state.error.get().map(|message|view!{<p class="error" role="alert">{message}</p>})}
        <Show when=move||draft.with(|d|!d.proposal_ids.is_empty())><p class="notice">"This draft references pending metadata proposals. Existing references are retained; publication requires approved definitions without pending proposals."</p></Show>
        {move||(!readonly.get()).then(||{let submit=submit.clone();let publish=publish.clone();let submit_context=submit_context.clone();let publish_context=publish_context.clone();view!{<div class="toolbar"><button disabled=move||!can_save.get() on:click=move|_|submit.submit(submit_context.clone(),generation,draft.get_untracked(),false)>"Save draft"</button>
            {publish_supported.then(||view!{<button class="secondary" disabled=move||!can_publish.get() on:click=move|_|publish.submit(publish_context.clone(),generation,draft.get_untracked(),true)>"Publish process"</button>})}
            <p class="muted">"Save edits before publishing. Publishing preserves an immutable process revision; later edits create a draft."</p></div>}})}
        <Show when=move||!disabled.get()&&dirty.get()><p class="muted" role="status">"Unsaved changes"</p></Show>
        <save::Feedback form=save context=context generation=generation dirty=dirty/>
    }
}
