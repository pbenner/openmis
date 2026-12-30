use crate::{
    app::Context,
    components::{
        load::Load,
        receipt::{Feedback, Receipt},
    },
    files::{
        Destination,
        command::{Command, Outcome},
    },
    state::ReadySession,
    transport::files::FileListing,
};
use leptos::prelude::*;
use openmis_contracts::{Wire, dto, values::Nullable};
#[component]
pub(super) fn Mutable(
    owner: dto::EntityRef,
    ready: ReadySession,
    context: Context,
    generation: u64,
) -> impl IntoView {
    let destination = RwSignal::new(Destination {
        owner: owner.clone(),
        directories: vec![],
    });
    let trashed = RwSignal::new(false);
    let cursor = RwSignal::new(None::<String>);
    let refresh = RwSignal::new(0_u64);
    let selected = RwSignal::new(None::<String>);
    let selected_snapshot = RwSignal::new(None::<String>);
    let current = StoredValue::new(owner.clone());
    let receipt = Receipt::<Command>::new(move |result| {
        match result {
            Outcome::File(file) if file.owner == current.get_value() => {
                selected.set(Some(file.id.0))
            }
            Outcome::Snapshot(snapshot) => selected_snapshot.set(Some(snapshot.id.0)),
            Outcome::Deleted(result) if result.target_type == "snapshot" => {
                selected_snapshot.set(None)
            }
            _ => selected.set(None),
        }
        cursor.set(None);
        refresh.update(|n| *n += 1);
    });
    let pending = receipt.clone();
    let disabled = Signal::derive(move || pending.locked());
    let load = Load::<FileListing>::new();
    let data = load.data;
    let loading = context.clone();
    Effect::new(move || {
        let destination = destination.get();
        let cursor = cursor.get();
        let trashed = trashed.get();
        let _ = refresh.get();
        let client = loading.client.clone();
        load.fetch(loading.clone(), generation, async move {
            let parent = destination.parent();
            client
                .list_entity_files(
                    &destination.owner,
                    match &parent {
                        Nullable::Value(id) => Some(id.0.as_str()),
                        Nullable::Null => None,
                    },
                    trashed,
                    cursor.as_deref(),
                )
                .await
        });
    });
    let revision = Signal::derive(move || {
        data.get()
            .and_then(Result::ok)
            .map(|list| list.revision.clone())
    });
    let name = RwSignal::new(String::new());
    let error = RwSignal::new(None::<String>);
    let submit = receipt.clone();
    let submitting = context.clone();
    let create = move |e: leptos::ev::SubmitEvent| {
        e.prevent_default();
        if disabled.get_untracked() {
            return;
        }
        let target = destination.get_untracked();
        let input = dto::CreateDirectoryRequest {
            owner: target.owner.clone(),
            parent_id: target.parent(),
            name: name.get_untracked(),
        };
        if crate::files::input_name(&input.name).is_err() || input.to_json().is_err() {
            error.set(Some(
                "Enter a name without path separators or control characters.".into(),
            ));
            leptos::task::spawn_local(async {
                if crate::browser::delay(0).await.is_ok() {
                    let _ = crate::browser::focus("new-file-directory");
                }
            });
            return;
        }
        error.set(None);
        submit.submit(submitting.clone(), generation, Command::Directory(input));
    };
    let can_create = ready.supports("create_directory")
        && ready.capabilities.write_mode == dto::CapabilitiesWriteMode::Enabled;
    let inspect = receipt.clone();
    let inspection = context.clone();
    let details_ready = ready.clone();
    let can_upload = ready.supports("create_transfer")
        && ready.capabilities.write_mode == dto::CapabilitiesWriteMode::Enabled;
    view! {<section class="panel file-panel" aria-label="Mutable files"><h2>"Mutable files"</h2><p>"Files attached to this record can be moved, copied and replaced. Capture a snapshot before replacing content you need to retain."</p>
        <Feedback form=receipt.clone() context=context.clone() generation=generation dirty=Signal::derive(||false) status_label="Refresh file operation status"/>
        <div class="toolbar"><button class="secondary" disabled=move||disabled.get() on:click=move|_|{trashed.set(false);destination.update(|d|d.directories.clear());cursor.set(None);selected.set(None);refresh.update(|n|*n+=1);}>"Active files"</button><button class="secondary" disabled=move||disabled.get() on:click=move|_|{trashed.set(true);destination.update(|d|d.directories.clear());cursor.set(None);selected.set(None);refresh.update(|n|*n+=1);}>"Trash"</button><button class="secondary" disabled=move||disabled.get() on:click=move|_|{cursor.set(None);refresh.update(|n|*n+=1);}>"Refresh file list"</button></div>
        {can_upload.then(||view!{<Show when=move||!trashed.get()&&!disabled.get()><div class="toolbar"><a class="button secondary" href=move||destination.with(|d|crate::transfers::new_link(&d.owner,match &d.parent(){Nullable::Value(id)=>Some(id.0.as_str()),Nullable::Null=>None},false))>"Attach files here"</a><a class="button secondary" href=move||crate::transfers::new_link(&current.get_value(),None,true)>"Register dataset files"</a></div></Show>})}
        <h3>{move||if trashed.get(){"Trashed content"}else{"Active content"}}</h3><p class="file-path">{move||destination.with(Destination::label)}</p>
        <button class="quiet" disabled=move||disabled.get()||destination.with(|d|d.directories.is_empty()) on:click=move|_|{destination.update(|d|{d.directories.pop();});cursor.set(None);}>"Up a file folder"</button>
        {move||match data.get(){
            None=>view!{<p role="status">"Loading mutable files…"</p>}.into_any(),
            Some(Err(e))=>view!{<p class="error" role="alert">{e.message().to_owned()}</p>}.into_any(),
            Some(Ok(list))=>{
                let next=match &list.page.page.next_cursor{Nullable::Value(c)=>Some(c.clone()),Nullable::Null=>None};let no_next=next.is_none();
                view! {{list.page.items.is_empty().then(||view!{<p>"No accessible entries on this page."</p>})}<ul class="file-list">{list.page.items.iter().map(|file|{
                    let id=file.id.0.clone();let folder=file.clone();
                    view!{<li><strong class="file-path">{file.name.clone()}</strong><p>{if file.kind==dto::EntityFileKind::Directory{"Directory"}else{"File"}}{" · "}{match file.state{dto::EntityFileState::Active=>"Active",dto::EntityFileState::Trashed=>"Trashed",dto::EntityFileState::Unavailable=>"Unavailable"}}</p><div class="toolbar"><button class="secondary" disabled=move||disabled.get() on:click=move|_|selected.set(Some(id.clone()))>{format!("Inspect {}",file.name)}</button>{(file.kind==dto::EntityFileKind::Directory).then(||view!{<button class="quiet" disabled=move||disabled.get()||destination.with(|d|d.directories.len()>=64) on:click=move|_|{destination.update(|d|d.directories.push((folder.id.clone(),folder.name.clone())));cursor.set(None);}>{format!("Open folder {}",file.name)}</button>})}</div></li>}
                }).collect_view()}</ul><button class="secondary" disabled=move||disabled.get()||no_next on:click={let next=next.clone();move|_|cursor.set(next.clone())}>"Next mutable files"</button>}.into_any()
            }
        }}
        {can_create.then(||view!{<Show when=move||!trashed.get()><details><summary>"Create directory"</summary><form on:submit=create.clone()><fieldset disabled=move||disabled.get()><label for="new-file-directory">"New directory name"</label><input id="new-file-directory" maxlength="255" prop:value=move||name.get() on:input=move|e|name.set(event_target_value(&e))/><p class="error" role="alert">{move||error.get()}</p><button>"Create directory"</button></fieldset></form></details></Show>})}
        {move||selected.get().map(|id|view!{<super::detail::Detail id=id owner=current.get_value() ready=details_ready.clone() context=inspection.clone() generation=generation refresh=refresh receipt=inspect.clone()/>})}
    </section>
    {ready.supports("list_snapshots").then(||view!{<crate::components::snapshots::Snapshots owner=owner ready=ready context=context generation=generation owner_revision=revision receipt=receipt selected=selected_snapshot refresh=refresh/>})}}
}
