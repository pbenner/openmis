//! Transfer views keep local staging, durable publication and cancellation distinct.
mod controller;
mod metadata;
mod navigation;
mod target;
use crate::{
    app::Context,
    browser,
    components::load::Load,
    state::ReadySession,
    transfers::{self, journal::Store},
};
use controller::Controller;
use leptos::prelude::*;
use openmis_contracts::{dto, values::Presence};

#[component]
pub fn Hub() -> impl IntoView {
    let id = RwSignal::new(String::new());
    view! {<div class="page-heading"><h1>"File transfers"</h1><p>"Attach files or register a dataset from its owner record. To resume, open the transfer from its operation or enter its identifier."</p></div><section class="panel"><a href="/operations">"Find a transfer operation"</a><form on:submit=move|e|{e.prevent_default();let value=id.get_untracked();if !value.is_empty()&&value.len()<=512{let _=browser::navigate(&transfers::link(&value));}}><label for="transfer-id">"Transfer identifier"</label><input id="transfer-id" maxlength="512" prop:value=move||id.get() on:input=move|e|id.set(event_target_value(&e))/><button disabled=move||id.get().is_empty()>"Open transfer"</button></form></section>}
}
#[component]
pub fn Transfer(id: Option<String>, ready: ReadySession) -> impl IntoView {
    let context = use_context::<Context>().expect("application context");
    let generation = context.generation();
    let store = Store::new(&context, &ready);
    let journal=match store.load(id.as_deref()){Ok(value)=>value,Err(e)=>return view!{<h1>"Transfer recovery unavailable"</h1><p role="alert">{e.message().to_owned()}</p><p>"Allow session storage, then reload. Existing operations remain available on the server."</p><a href="/operations">"Inspect operations"</a>}.into_any()};
    let controller = Controller::new(context.clone(), generation, store, journal);
    let target = RwSignal::new(None::<dto::TransferTarget>);
    let load = Load::<target::Target>::new();
    let destination = load.data;
    if let Some(id) = &id {
        controller.refresh(id.clone());
    } else if controller.journal.get_untracked().is_none() {
        load.fetch(context.clone(), generation, target::load(context.clone()));
    }
    let navigation_context = StoredValue::new(context.clone());
    let control = StoredValue::new_local(controller.clone());
    let busy = controller.busy;
    let transfer = controller.transfer;
    let operation = controller.operation;
    let journal = controller.journal;
    let message = controller.message;
    let failed = controller.failed;
    let progress = controller.progress;
    let selected = controller.selected;
    let selected_count = RwSignal::new(0_usize);
    let locked = Signal::derive(move || busy.get() || journal.get().is_some());
    let readonly = ready.capabilities.write_mode != dto::CapabilitiesWriteMode::Enabled;
    let upload = ready.supports("create_transfer")
        && ready.supports("put_transfer_chunk")
        && ready.supports("list_transfer_chunks")
        && !readonly;
    let publish = ready.supports("finalize_transfer") && !readonly;
    let cancel = ready.supports("cancel_transfer") && !readonly;
    let state_allows_stage = Signal::derive(move || {
        transfer.with(|t| {
            t.as_ref().is_none_or(|t| {
                matches!(
                    t.state,
                    dto::TransferState::Created
                        | dto::TransferState::Uploading
                        | dto::TransferState::Staged
                )
            })
        })
    });
    let file_page = RwSignal::new(0_usize);
    let is_new = id.is_none();
    view!{<a class="back-link" href="/transfers">"← File transfers"</a><div class="page-heading"><h1>"File transfer"</h1><p>"Files remain staged until publication completes. Closing this page pauses local work; it does not cancel a server operation."</p></div>
        {readonly.then(||view!{<p class="notice">"File changes are unavailable while this installation is read only or blocked."</p>})}
        {move || {
            if is_new && journal.get().is_none() {
                match destination.get() {
                    None => view! {<p role="status">"Loading transfer destination…"</p>}.into_any(),
                    Some(Err(e)) => view! {<p class="error" role="alert">{e.message().to_owned()}</p><p>"Return to the owner record and select its current destination or file version."</p>}.into_any(),
                    Some(Ok(d)) => {
                        target.set(d.initial.clone());
                        view! {
                            <section class="panel"><h2>"Destination"</h2><p>{d.label.clone()}</p><a href=crate::records::link(&d.owner.kind,&d.owner.id.0)>"Open owner record"</a></section>
                            {d.dataset.then(|| view! {<metadata::Metadata owner=d.owner.clone() context=context.clone() generation=generation ready=ready.clone() target=target locked=locked/>})}
                        }.into_any()
                    }
                }
            } else { ().into_any() }
        }}
        {move||journal.get().filter(|j|j.transfer.is_none()).map(|j|view!{<p class="notice">"A transfer creation request is retained in this tab. Retry it using the original selected files; it will keep the same destination and request key."</p><p>{target_label(&j.input.target)}</p>})}
        <section class="panel"><h2>"Local files"</h2><p>"Choose files, or choose a directory to preserve its relative paths. Empty directories are not included. Resume requires the original paths, sizes and content; selecting files does not upload them."</p>
            <fieldset disabled=move||busy.get()||!upload||!state_allows_stage.get()>
                {if crate::desktop::available(){view!{
                    <button type="button" on:click=move|_|choose_native(false,selected,selected_count,failed,message,busy)>"Select files"</button>
                    <button type="button" on:click=move|_|choose_native(true,selected,selected_count,failed,message,busy)>"Select directory"</button>
                }.into_any()}else{view!{
                <label for="transfer-files">"Select files"</label><input id="transfer-files" type="file" multiple on:change=move|e|{match transfers::browser::event_files(&e){Ok(files)=>{selected_count.set(files.len());selected.set(files);failed.set(false);message.set(None);},Err(e)=>{selected_count.set(0);selected.set(vec![]);failed.set(true);message.set(Some(e.message().into()));}}}/>
                <label for="transfer-directory">"Select directory"</label>{view!{<input id="transfer-directory" type="file" multiple=true on:change=move|e|{match transfers::browser::event_files(&e){Ok(files)=>{selected_count.set(files.len());selected.set(files);failed.set(false);message.set(None);},Err(e)=>{selected_count.set(0);selected.set(vec![]);failed.set(true);message.set(Some(e.message().into()));}}}/>}.attr("webkitdirectory", "")}
                }.into_any()}}
                <p role="status">{move||format!("{} local files selected",selected_count.get())}</p>
                <button disabled=move||selected_count.get()==0||(!is_new&&transfer.get().is_none()) on:click=move|_|control.with_value(|c|c.stage(target.get_untracked()))>"Start or resume staging"</button>
            </fieldset>
            <button class="secondary" disabled=move||!busy.get() on:click=move|_|control.with_value(Controller::pause)>"Pause local work"</button>
            {move||progress.get().map(|p|view!{<div role="status" aria-live="polite"><p>{p.phase}{" · "}{p.path}</p><progress max=p.total.max(1).to_string() value=p.done.to_string() aria-label="Current transfer pass"></progress><p>{format!("{} / {} bytes in this pass",p.done,p.total)}</p></div>})}
            <div class=move||if failed.get(){"error"}else{"notice"} role=move||if failed.get(){"alert"}else{"status"} id="transfer-error" tabindex="-1">{move||message.get()}</div>
        </section>
        {move||transfer.get().map(|t|{let id=t.id.0.clone();let can_stop=matches!(t.state,dto::TransferState::Created|dto::TransferState::Uploading|dto::TransferState::Staged|dto::TransferState::Publishing);let staged=matches!(t.state,dto::TransferState::Created|dto::TransferState::Uploading|dto::TransferState::Staged);let files=t.files.clone();let count=files.len();view!{<section class="panel"><h2>"Server transfer state"</h2><p role="status" class="status-pill">{transfers::state_label(&t.state)}</p><p class="record-id">{t.id.0.clone()}</p><p>{target_label(&t.target)}</p><p>{format!("{} accepted chunks · staging expiry {}",t.received_chunks.0,t.expires_at.0)}</p>
            <div class="toolbar"><button class="secondary" disabled=move||busy.get() on:click=move|_|control.with_value(|c|c.refresh(id.clone()))>"Refresh transfer status"</button><button disabled=move||busy.get()||!publish||!staged||!journal.with(|j|j.as_ref().is_some_and(|j|j.finalize.is_some())) on:click=move|_|control.with_value(|c|c.submit(false))>"Publish staged files"</button><button class="danger-outline" disabled=move||busy.get()||!cancel||!can_stop on:click=move|_|control.with_value(|c|c.submit(true))>"Cancel transfer"</button></div>
            <p>"Cancellation can be too late after a durable publication decision. The confirmed server outcome remains authoritative."</p>
            <details><summary>"Transfer file manifest"</summary><ul class="file-list">{move||files.iter().skip(file_page.get()*25).take(25).map(|f|view!{<li><strong class="file-path">{f.logical_path.clone()}</strong><p>{format!("{} bytes · {} chunks",f.size_bytes.0,f.chunk_count.0)}</p></li>}).collect_view()}</ul><button class="secondary" disabled=move||file_page.get()==0 on:click=move|_|file_page.update(|p|*p-=1)>"Previous manifest files"</button><button class="secondary" disabled=move||{(file_page.get()+1)*25>=count} on:click=move|_|file_page.update(|p|*p+=1)>"Next manifest files"</button></details>
            {(t.state==dto::TransferState::Committed).then(||view!{<h3>"Published resources"</h3><ul>{t.published_resources.iter().map(|r|match r.kind{dto::TransferPublishedResourcesItemKind::Dataset=>view!{<li><a href=crate::records::link(&dto::EntityKind::Datasets,&r.id.0)>{format!("Dataset {}",r.id.0)}</a></li>}.into_any(),dto::TransferPublishedResourcesItemKind::EntityFile=>view!{<li class="record-id">{format!("File {}",r.id.0)}</li>}.into_any()}).collect_view()}</ul>})}
            <navigation::Navigation target=t.target.clone() restart=matches!(t.state,dto::TransferState::Cancelled|dto::TransferState::Expired|dto::TransferState::Failed) context=navigation_context.get_value() generation=generation/>
        </section>}})}
        {move||operation.get().map(|op|view!{<section class="panel"><h2>"Recorded operation"</h2><p>{crate::state::operation_label(&op.state)}</p><p>{crate::management::outcome_description(&op)}</p>{match op.error{Presence::Present(e)=>Some(view!{<p class="error" role="alert">{e.detail}</p>}),Presence::Missing=>None}}<a href=format!("/operations/{}",percent_encoding::utf8_percent_encode(&op.id.0,percent_encoding::NON_ALPHANUMERIC))>"Inspect operation outcome"</a></section>})}
    }.into_any()
}
fn target_label(target: &dto::TransferTarget) -> String {
    match target {
        dto::TransferTarget::DatasetRegistration {
            owner, type_code, ..
        } => format!("Register dataset of type {type_code} on {}", owner.id.0),
        dto::TransferTarget::EntityFiles { owner, .. } => format!("Attach files to {}", owner.id.0),
        dto::TransferTarget::EntityFileReplacement { file_id, .. } => {
            format!("Replace content of file {}", file_id.0)
        }
    }
}

fn choose_native(
    directory: bool,
    selected: RwSignal<Vec<transfers::browser::Selection>, LocalStorage>,
    count: RwSignal<usize>,
    failed: RwSignal<bool>,
    message: RwSignal<Option<String>>,
    busy: RwSignal<bool>,
) {
    if busy.get_untracked() {
        return;
    }
    busy.set(true);
    leptos::task::spawn_local(async move {
        match transfers::desktop::choose(directory).await {
            Ok(files) => {
                count.try_set(files.len());
                selected.try_set(files);
                failed.try_set(false);
                message.try_set(None);
            }
            Err(transfers::staging::Failure::Transport(crate::transport::UiError::Cancelled)) => {}
            Err(e) => {
                count.try_set(0);
                selected.try_set(vec![]);
                failed.try_set(true);
                message.try_set(Some(e.message().into()));
            }
        }
        busy.try_set(false);
    });
}
