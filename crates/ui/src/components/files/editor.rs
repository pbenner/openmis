use crate::{
    app::Context,
    browser,
    components::receipt::Receipt,
    files::{Destination, command::Command},
    state::ReadySession,
};
use leptos::prelude::*;
use openmis_contracts::{Wire, dto, values::Presence};

#[component]
pub(super) fn Editor(
    file: dto::EntityFile,
    ready: ReadySession,
    context: Context,
    generation: u64,
    receipt: Receipt<Command>,
) -> impl IntoView {
    if ready.capabilities.write_mode != dto::CapabilitiesWriteMode::Enabled
        || file.state == dto::EntityFileState::Unavailable
    {
        return view! {<p class="muted">"File changes are unavailable in the current mode."</p>}
            .into_any();
    }
    let active = file.state == dto::EntityFileState::Active;
    let actions = if active {
        vec![
            ("annotate", "Edit OpenMIS annotations", "update_entity_file"),
            ("rename", "Rename", "move_entity_file"),
            ("move", "Move", "move_entity_file"),
            ("copy", "Copy", "copy_entity_file"),
            ("trash", "Move to trash", "trash_entity_file"),
        ]
    } else {
        vec![
            ("restore", "Restore", "restore_entity_file"),
            ("purge", "Permanently delete", "purge_entity_file"),
        ]
    };
    let actions = actions
        .into_iter()
        .filter(|(_, _, operation)| ready.supports(operation))
        .collect::<Vec<_>>();
    if actions.is_empty() {
        return ().into_any();
    }
    let action = RwSignal::new(actions[0].0.to_owned());
    let name = RwSignal::new(file.name.clone());
    let description = RwSignal::new(match &file.description {
        Presence::Present(d) => d.clone(),
        Presence::Missing => String::new(),
    });
    let metadata = RwSignal::new(match &file.metadata {
        Presence::Present(m) => m.0.clone(),
        Presence::Missing => String::new(),
    });
    let restored_name = RwSignal::new(String::new());
    let relocated = RwSignal::new(false);
    let confirmed = RwSignal::new(false);
    let destination = RwSignal::new(Destination {
        owner: file.owner.clone(),
        directories: vec![],
    });
    let error = RwSignal::new(None::<(String, &'static str)>);
    let pending = receipt.clone();
    let disabled = Signal::derive(move || pending.locked());
    let current = StoredValue::new(file);
    let submitting = context.clone();
    let allowed = StoredValue::new(actions.clone());
    let submit = move |e: leptos::ev::SubmitEvent| {
        e.prevent_default();
        if disabled.get_untracked() {
            return;
        }
        error.set(None);
        let file = current.get_value();
        let action = action.get_untracked();
        if !allowed.with_value(|a| a.iter().any(|(name, _, _)| *name == action)) {
            return;
        }
        let intent = (|| match action.as_str() {
            "annotate" => {
                let description = description.get_untracked();
                let metadata = metadata.get_untracked();
                let input = dto::UpdateEntityFileRequest {
                    description: if description
                        != match &file.description {
                            Presence::Present(d) => d.as_str(),
                            Presence::Missing => "",
                        } {
                        Presence::Present(description)
                    } else {
                        Presence::Missing
                    },
                    metadata: if metadata
                        != match &file.metadata {
                            Presence::Present(m) => m.0.as_str(),
                            Presence::Missing => "",
                        } {
                        Presence::Present(dto::JsonText(metadata))
                    } else {
                        Presence::Missing
                    },
                };
                if input.description.is_missing() && input.metadata.is_missing() {
                    return Err((
                        "Change the description or annotation metadata first.",
                        "file-description",
                    ));
                }
                input.to_json().map_err(|_| {
                    (
                        "Enter valid JSON for the annotation metadata, or keep its previous value.",
                        "file-metadata",
                    )
                })?;
                Ok(Command::Annotate { file, input })
            }
            "rename" | "move" | "copy" => {
                let target = destination.get_untracked();
                let input = dto::MoveCopyFileRequest {
                    destination_owner: if action == "rename" {
                        file.owner.clone()
                    } else {
                        target.owner.clone()
                    },
                    destination_parent_id: if action == "rename" {
                        file.parent_id.clone()
                    } else {
                        target.parent()
                    },
                    name: Presence::Present(name.get_untracked()),
                };
                input.to_json().map_err(|_| {
                    (
                        "Enter a valid name and choose an accessible destination.",
                        "file-action-name",
                    )
                })?;
                Ok(Command::Move {
                    file,
                    input,
                    copy: action == "copy",
                })
            }
            "trash" => Ok(Command::Trash(file)),
            "restore" => {
                let name = restored_name.get_untracked();
                let input = dto::RestoreFileRequest {
                    destination_parent_id: if relocated.get_untracked() {
                        Presence::Present(destination.get_untracked().parent())
                    } else {
                        Presence::Missing
                    },
                    name: if name.is_empty() {
                        Presence::Missing
                    } else {
                        Presence::Present(name)
                    },
                };
                input
                    .to_json()
                    .map_err(|_| ("Enter a valid restored name.", "file-restored-name"))?;
                Ok(Command::Restore { file, input })
            }
            "purge" if confirmed.get_untracked() => Ok(Command::Purge(file)),
            "purge" => Err((
                "Confirm permanent deletion before continuing.",
                "file-purge-confirmation",
            )),
            _ => Err(("Choose an available action.", "file-action")),
        })();
        match intent {
            Ok(intent) => receipt.submit(submitting.clone(), generation, intent),
            Err((message, target)) => {
                error.set(Some((message.into(), target)));
                leptos::task::spawn_local(async {
                    if browser::delay(0).await.is_ok() {
                        let _ = browser::focus("file-action-errors");
                    }
                });
            }
        }
    };
    let context = StoredValue::new(context);
    view! {<form class="file-editor" on:submit=submit>
        {move||error.get().map(|(message,target)|view!{<section id="file-action-errors" tabindex="-1" role="alert" class="error-summary"><h4>"Review the file action"</h4><a href=format!("#{target}")>{message}</a></section>})}
        <fieldset disabled=move||disabled.get()><legend>"Change selected content"</legend><label for="file-action">"File action"</label><select id="file-action" prop:value=move||action.get() on:change=move|e|{action.set(event_target_value(&e));confirmed.set(false);error.set(None);}>{actions.iter().map(|(value,label,_)|view!{<option value=*value>{*label}</option>}).collect_view()}</select>
        <Show when=move||action.get()=="annotate"><label for="file-description">"OpenMIS description"</label><textarea id="file-description" prop:value=move||description.get() on:input=move|e|description.set(event_target_value(&e))></textarea><label for="file-metadata">"OpenMIS annotation metadata (JSON)"</label><textarea id="file-metadata" spellcheck="false" prop:value=move||metadata.get() on:input=move|e|metadata.set(event_target_value(&e))></textarea><p class="muted">"Use a JSON object for annotation metadata. These annotations remain OpenMIS-only."</p></Show>
        <Show when=move||matches!(action.get().as_str(),"rename"|"move"|"copy")><label for="file-action-name">"New file or directory name"</label><input id="file-action-name" maxlength="255" prop:value=move||name.get() on:input=move|e|name.set(event_target_value(&e))/></Show>
        <Show when=move||matches!(action.get().as_str(),"move"|"copy")><super::picker::DirectoryPicker destination=destination context=context.get_value() generation=generation disabled=disabled allow_owner_change=true/></Show>
        <Show when=move||action.get()=="trash"><p>"Move this item and any contained files to trash. It can be restored while its trashed content remains available."</p></Show>
        <Show when=move||action.get()=="restore"><label for="file-restored-name">"Restored name (optional)"</label><input id="file-restored-name" maxlength="255" prop:value=move||restored_name.get() on:input=move|e|restored_name.set(event_target_value(&e))/><label class="check-label"><input type="checkbox" prop:checked=move||relocated.get() on:change=move|e|relocated.set(event_target_checked(&e))/>"Choose a different destination folder"</label><p>"Leave the destination unchanged to restore to its original location. Directory restores may merge with an existing directory."</p><Show when=move||relocated.get()><super::picker::DirectoryPicker destination=destination context=context.get_value() generation=generation disabled=disabled allow_owner_change=false/></Show></Show>
        <Show when=move||action.get()=="purge"><p class="notice">"Permanent deletion removes the trashed content and its retained native file versions."</p><label class="check-label"><input id="file-purge-confirmation" type="checkbox" prop:checked=move||confirmed.get() on:change=move|e|confirmed.set(event_target_checked(&e))/>"I understand that this permanently deletes content and retained versions"</label></Show>
        <button class=move||if action.get()=="purge"{"danger-outline"}else{""}>{move||match action.get().as_str(){"annotate"=>"Save file annotations","rename"=>"Rename content","move"=>"Move content","copy"=>"Copy content","trash"=>"Move content to trash","restore"=>"Restore content","purge"=>"Permanently delete content",_=>"Apply file action"}}</button></fieldset>
    </form>}.into_any()
}
