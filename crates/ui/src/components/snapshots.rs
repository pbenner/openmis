//! Named groups and attribution are OpenMIS-only; manifests pin native file versions.
use crate::{
    app::Context,
    browser,
    components::{load::Load, receipt::Receipt},
    files::command::Command,
    state::ReadySession,
};
use leptos::prelude::*;
use openmis_contracts::{Wire, dto, values::Nullable};
#[component]
pub fn Snapshots(
    owner: dto::EntityRef,
    ready: ReadySession,
    context: Context,
    generation: u64,
    owner_revision: Signal<Option<String>>,
    receipt: Receipt<Command>,
    selected: RwSignal<Option<String>>,
    refresh: RwSignal<u64>,
) -> impl IntoView {
    let cursor = RwSignal::new(None::<String>);
    let load = Load::<dto::SnapshotPage>::new();
    let data = load.data;
    let current = StoredValue::new(owner);
    Effect::new(move || {
        let _ = refresh.get();
        if cursor.get_untracked().is_some() {
            cursor.set(None);
        }
    });
    let loading = context.clone();
    Effect::new(move || {
        let _ = refresh.get();
        let cursor = cursor.get();
        let owner = current.get_value();
        let client = loading.client.clone();
        load.fetch(loading.clone(), generation, async move {
            client.list_snapshots(&owner, cursor.as_deref()).await
        });
    });
    let label = RwSignal::new(String::new());
    let error = RwSignal::new(None::<String>);
    let pending = receipt.clone();
    let disabled = Signal::derive(move || pending.locked());
    let submit = receipt.clone();
    let submitting = context.clone();
    let create = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        if disabled.get_untracked() {
            return;
        }
        let Some(revision) = owner_revision.get_untracked() else {
            error.set(Some(
                "Refresh the file list before creating a snapshot.".into(),
            ));
            return;
        };
        let input = dto::CreateSnapshotRequest {
            label: label.get_untracked(),
        };
        if crate::files::snapshot_label(&input.label).is_err() || input.to_json().is_err() {
            error.set(Some("Enter a valid snapshot label.".into()));
            leptos::task::spawn_local(async {
                if browser::delay(0).await.is_ok() {
                    let _ = browser::focus("snapshot-label");
                }
            });
            return;
        }
        error.set(None);
        submit.submit(
            submitting.clone(),
            generation,
            Command::Snapshot {
                owner: current.get_value(),
                revision,
                input,
            },
        );
    };
    let can_create = ready.supports("create_snapshot")
        && ready.capabilities.write_mode == dto::CapabilitiesWriteMode::Enabled;
    let can_download = ready.supports("download_entity_file");
    let can_delete = ready.supports("delete_snapshot")
        && ready.capabilities.write_mode == dto::CapabilitiesWriteMode::Enabled;
    view! {<section class="panel snapshot-panel"><h2>"Snapshots"</h2><p>"Snapshot groups capture the active files attached to this record. Group labels and attribution are visible only in OpenMIS; the retained file versions remain in native storage."</p>
        <button class="secondary" disabled=move||disabled.get() on:click=move|_|{cursor.set(None);refresh.update(|n|*n+=1);}>"Refresh snapshots"</button>
        {can_create.then(||view!{<form class="snapshot-create" on:submit=create><fieldset disabled=move||disabled.get()||owner_revision.get().is_none()><label for="snapshot-label">"OpenMIS snapshot label"</label><input id="snapshot-label" maxlength="512" prop:value=move||label.get() aria-invalid=move||if error.get().is_some(){"true"}else{"false"} on:input=move|e|label.set(event_target_value(&e))/><p class="error" role="alert">{move||error.get()}</p><button>"Create snapshot"</button></fieldset></form>})}
        {move||match data.get(){
            None=>view!{<p role="status">"Loading snapshots…"</p>}.into_any(),
            Some(Err(e))=>view!{<p class="error" role="alert">{e.message().to_owned()}</p>}.into_any(),
            Some(Ok(page))=>{
                let next=match &page.page.next_cursor{Nullable::Value(c)=>Some(c.clone()),Nullable::Null=>None};let no_next=next.is_none();
                view!{{page.items.is_empty().then(||view!{<p>"No accessible snapshot groups on this page."</p>})}<ul class="snapshot-list">{page.items.iter().map(|snapshot|{let id=snapshot.id.0.clone();view!{<li><strong>{snapshot.label.clone()}</strong><p>{format!("{} files · {}",snapshot.file_count.0,super::files::attribution(&snapshot.created))}</p><button class="secondary" disabled=move||disabled.get() on:click=move|_|selected.set(Some(id.clone()))>{format!("Open snapshot {}",snapshot.label)}</button></li>}}).collect_view()}</ul><button class="secondary" disabled=move||disabled.get()||no_next on:click={let next=next.clone();move|_|cursor.set(next.clone())}>"Next snapshot groups"</button>}.into_any()
            }
        }}
        {move||selected.get().map(|id|view!{<Detail id=id owner=current.get_value() context=context.clone() generation=generation disabled=disabled receipt=receipt.clone() can_delete=can_delete can_download=can_download/>})}
    </section>}
}
#[component]
fn Detail(
    id: String,
    owner: dto::EntityRef,
    context: Context,
    generation: u64,
    disabled: Signal<bool>,
    receipt: Receipt<Command>,
    can_delete: bool,
    can_download: bool,
) -> impl IntoView {
    let cursor = RwSignal::new(None::<String>);
    let load = Load::<(dto::Snapshot, dto::SnapshotEntryPage)>::new();
    let data = load.data;
    let loading = context.clone();
    Effect::new(move || {
        let cursor = cursor.get();
        let id = id.clone();
        let owner = owner.clone();
        let client = loading.client.clone();
        load.fetch(loading.clone(), generation, async move {
            let snapshot = client.get_snapshot(&id).await?;
            if snapshot.owner != owner {
                return Err(crate::transport::UiError::Protocol);
            }
            let entries = client.list_snapshot_entries(&id, cursor.as_deref()).await?;
            Ok((snapshot, entries))
        });
    });
    let confirmed = RwSignal::new(false);
    view! {<section class="snapshot-detail" aria-label="Selected snapshot"><h3>"Captured file versions"</h3><p>"The manifest records exact content versions. Retrieval checks their current availability and your access; a file purge can remove retained bytes."</p>
        {move||match data.get(){
            None=>view!{<p role="status">"Loading snapshot entries…"</p>}.into_any(),
            Some(Err(e))=>view!{<p class="error" role="alert">{e.message().to_owned()}</p>}.into_any(),
            Some(Ok(result))=>{
                let (snapshot,entries)=&*result;
                let next=match &entries.page.next_cursor{Nullable::Value(c)=>Some(c.clone()),Nullable::Null=>None};let no_next=next.is_none();
                let snapshot=snapshot.clone();let retire=receipt.clone();let retiring=context.clone();
                view! {<h4>{snapshot.label.clone()}</h4><p>"OpenMIS attribution: "{super::files::attribution(&snapshot.created)}</p>
                    {entries.items.is_empty().then(||view!{<p>"No captured files on this page."</p>})}
                    <ul class="file-list">{entries.items.iter().map(|entry|view!{<li><strong class="file-path">{entry.logical_path.clone()}</strong><dl><dt>"File identifier"</dt><dd class="record-id">{entry.file_id.0.clone()}</dd><dt>"Captured version"</dt><dd class="record-id">{entry.file_version.0.clone()}</dd><dt>"Size"</dt><dd>{format!("{} bytes",entry.size_bytes.0)}</dd></dl>{can_download.then(||view!{<crate::components::download::Download source=crate::transport::transfers::Download::EntityFile{file:entry.file_id.0.clone(),version:entry.file_version.0.clone()} size=entry.size_bytes.0.clone() name=entry.logical_path.clone() context=context.clone() generation=generation/>})}</li>}).collect_view()}</ul>
                    <button class="secondary" disabled=move||disabled.get()||no_next on:click={let next=next.clone();move|_|cursor.set(next.clone())}>"Next snapshot entries"</button><button class="quiet" disabled=move||disabled.get()||cursor.get().is_none() on:click=move|_|cursor.set(None)>"First snapshot entries"</button>
                    {can_delete.then(||view!{<fieldset disabled=move||disabled.get()><legend>"Remove OpenMIS group"</legend><p>"This removes the group label from ordinary views. The audit manifest and retained native file versions are kept; this does not delete file content."</p><label class="check-label"><input type="checkbox" prop:checked=move||confirmed.get() on:change=move|e|confirmed.set(event_target_checked(&e))/>"Remove this OpenMIS snapshot group"</label><button class="danger-outline" disabled=move||!confirmed.get() on:click=move|_|{if confirmed.get_untracked()&&!disabled.get_untracked(){retire.submit(retiring.clone(),generation,Command::RetireSnapshot(snapshot.clone()));}}>"Remove snapshot group"</button></fieldset>})}
                }.into_any()
            }
        }}
    </section>}
}
