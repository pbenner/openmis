use super::{grant::GrantForm, identity::IdentityForm, mutation::Change, pickers::SubjectPicker};
use crate::{
    access::{Entry, Section, scope_name},
    app::Context,
    components::receipt::{Feedback, Receipt},
    state::ReadySession,
};
use leptos::prelude::*;
use openmis_contracts::{dto, values::Presence};
#[component]
pub(super) fn Editor(
    entry: Option<Entry>,
    section: Section,
    group: String,
    context: Context,
    generation: u64,
    ready: ReadySession,
    completed: Callback<Option<Entry>>,
    selected: RwSignal<Option<Entry>>,
) -> impl IntoView {
    let editable = ready.capabilities.write_mode == dto::CapabilitiesWriteMode::Enabled;
    let operation = match &entry {
        Some(Entry::Identity(_)) => "update_identity",
        Some(Entry::Group(_)) => "update_group",
        Some(Entry::Role(_)) => "unsupported",
        Some(Entry::Membership(_)) => "delete_membership",
        Some(Entry::Grant(_)) => "delete_grant",
        None => match section {
            Section::Identities => "create_identity",
            Section::Groups => "create_group",
            Section::Memberships => "create_membership",
            Section::Grants => "create_grant",
            Section::Roles => "unsupported",
        },
    };
    let can_edit = editable && ready.supports(operation);
    let detail = match &entry {
        Some(Entry::Identity(v)) => format!("Identity {} · revision {}", v.user_name, v.revision.0),
        Some(Entry::Group(v)) => format!("Group {} · revision {}", v.code, v.revision.0),
        Some(Entry::Membership(v)) => format!(
            "Identity {} belongs to group {} · revision {}",
            v.identity_id.0, v.group_id.0, v.revision.0
        ),
        Some(Entry::Grant(v)) => format!(
            "Role {} · {} · revision {}",
            v.role,
            scope_name(&v.scope),
            v.revision.0
        ),
        Some(Entry::Role(v)) => format!(
            "{}: {}. Supported scopes: {}. Actions: {}",
            v.code,
            v.description,
            v.supported_scopes
                .iter()
                .map(|s| match s {
                    dto::RoleDefinitionSupportedScopesItem::Instance => "installation",
                    dto::RoleDefinitionSupportedScopesItem::Space => "space",
                    dto::RoleDefinitionSupportedScopesItem::Project => "project",
                })
                .collect::<Vec<_>>()
                .join(", "),
            v.actions.join(", ")
        ),
        None => String::new(),
    };
    let error = RwSignal::new(None::<String>);
    let reload_entry = entry.clone();
    let reloading = context.clone();
    let reloadable = matches!(entry, Some(Entry::Identity(_) | Entry::Group(_)));
    let delete = entry
        .clone()
        .filter(|v| !matches!(v, Entry::Role(_)))
        .filter(|v| {
            editable
                && ready.supports(match v {
                    Entry::Identity(_) => "delete_identity",
                    Entry::Group(_) => "delete_group",
                    Entry::Membership(_) => "delete_membership",
                    Entry::Grant(_) => "delete_grant",
                    Entry::Role(_) => "unsupported",
                })
        });
    let editor = if can_edit {
        match entry.clone(){
        Some(Entry::Identity(v))=>view!{<IdentityForm original=Some(v) context=context.clone() generation=generation completed=completed/>}.into_any(),
        Some(Entry::Group(v))=>view!{<GroupForm original=Some(v) context=context.clone() generation=generation completed=completed/>}.into_any(),
        None if section==Section::Identities=>view!{<IdentityForm original=None context=context.clone() generation=generation completed=completed/>}.into_any(),
        None if section==Section::Groups=>view!{<GroupForm original=None context=context.clone() generation=generation completed=completed/>}.into_any(),
        None if section==Section::Grants=>view!{<GrantForm context=context.clone() generation=generation completed=completed/>}.into_any(),
        None if section==Section::Memberships&&!group.is_empty()=>view!{<MembershipForm group=group context=context.clone() generation=generation completed=completed/>}.into_any(),
        _=>().into_any(),
    }
    } else {
        ().into_any()
    };
    let changed = use_context::<crate::components::receipt::AccessRefresh>();
    let reload = crate::components::load::Load::<Entry>::new();
    let reloaded = reload.data;
    Effect::new(move || {
        if let Some(result) = reloaded.get() {
            match result {
                Ok(value) => {
                    error.set(None);
                    selected.set(Some((*value).clone()));
                }
                Err(e) => {
                    error.set(Some(e.message().into()));
                    if matches!(&e,crate::transport::UiError::Problem(p) if matches!(p.status.as_u64(),Some(403|404)))
                        && let Some(changed) = changed
                    {
                        changed.0.run(());
                    }
                }
            }
        }
    });

    view! {<section aria-label="Selected access entry">{(!detail.is_empty()).then(||view!{<p>{detail}</p>})}
        {entry.is_some().then(||view!{<button class="quiet" on:click=move|_|selected.set(None)>"Close selected entry"</button>})}
        {reloadable.then(||view!{<button class="secondary" on:click=move|_|{
            let client=reloading.client.clone();let entry=reload_entry.clone();
            reload.fetch(reloading.clone(),generation,async move {match entry {
                Some(Entry::Identity(value))=>client.get_identity(&value.id.0).await.map(Entry::Identity),
                Some(Entry::Group(value))=>client.get_group(&value.id.0).await.map(Entry::Group),
                _=>Err(crate::transport::UiError::Protocol),
            }});
        }>"Discard edits and reload selected entry"</button>})}
        {move||error.get().map(|e|view!{<p class="error" role="alert">{e}</p>})}
        {editor}
        {delete.map(|entry|view!{<DeleteEntry entry=entry context=context generation=generation completed=completed/>})}
        {(!editable&&section!=Section::Roles).then(||view!{<p class="notice">"Access changes are unavailable while this installation is read-only."</p>})}
    </section>}
}
#[component]
fn GroupForm(
    original: Option<dto::Group>,
    context: Context,
    generation: u64,
    completed: Callback<Option<Entry>>,
) -> impl IntoView {
    let creating = original.is_none();
    let code = RwSignal::new(
        original
            .as_ref()
            .map(|v| v.code.clone())
            .unwrap_or_default(),
    );
    let description = RwSignal::new(
        original
            .as_ref()
            .and_then(|v| match &v.description {
                Presence::Present(s) => Some(s.clone()),
                Presence::Missing => None,
            })
            .unwrap_or_default(),
    );
    let receipt = Receipt::<Change>::new(move |v| completed.run(v));
    let locked = receipt.clone();
    let disabled = Signal::derive(move || locked.locked());
    let error = receipt.error;
    let submit = receipt.clone();
    let submitting = context.clone();
    view! {<section class="panel"><h2>{if creating{"Add group"}else{"Edit group"}}</h2><form on:submit=move|event|{event.prevent_default();if submit.locked(){return;}
            if code.get_untracked().trim().is_empty(){error.set(Some("Enter a group code.".into()));return;}let change=match original.clone(){Some(old)=>Change::UpdateGroup(old,dto::GroupPatch{description:description.get_untracked()}),None=>Change::CreateGroup(dto::GroupRequest{code:code.get_untracked(),description:Presence::Present(description.get_untracked())})};submit.submit(submitting.clone(),generation,change);}>
    <fieldset disabled=move||disabled.get()><label for="access-group-code">"Group code"</label><input id="access-group-code" disabled=!creating prop:value=move||code.get() on:input=move|e|code.set(event_target_value(&e)) required maxlength="256"/><label for="access-group-description">"Group description"</label><textarea id="access-group-description" prop:value=move||description.get() on:input=move|e|description.set(event_target_value(&e)) maxlength="2000"></textarea><button type="submit">{if creating{"Add group"}else{"Save group"}}</button></fieldset></form><Feedback form=receipt context=context generation=generation dirty=Signal::derive(||false)/></section>}
}
#[component]
fn MembershipForm(
    group: String,
    context: Context,
    generation: u64,
    completed: Callback<Option<Entry>>,
) -> impl IntoView {
    let identity = RwSignal::new(String::new());
    let receipt = Receipt::<Change>::new(move |v| completed.run(v));
    let error = receipt.error;
    let locked = receipt.clone();
    let disabled = Signal::derive(move || locked.locked());
    let submit = receipt.clone();
    let submitting = context.clone();
    let target = group.clone();
    view! {<section class="panel"><h2>"Add group member"</h2><p>{format!("Group: {group}. Its grants take effect for the added identity.")}</p><form on:submit=move|e|{e.prevent_default();if submit.locked(){return;}
            if identity.get_untracked().is_empty(){error.set(Some("Choose an identity.".into()));return;}submit.submit(submitting.clone(),generation,Change::CreateMembership(target.clone(),dto::CreateMembershipRequest{identity_id:dto::Id(identity.get_untracked())}));}>
    <SubjectPicker context=context.clone() generation=generation kind=dto::SubjectKind::Identity value=identity disabled=disabled label="Member identity"/><button type="submit" disabled=move||disabled.get()>"Add member"</button></form><Feedback form=receipt context=context generation=generation dirty=Signal::derive(||false)/></section>}
}
#[component]
fn DeleteEntry(
    entry: Entry,
    context: Context,
    generation: u64,
    completed: Callback<Option<Entry>>,
) -> impl IntoView {
    let label = entry.label();
    let confirmed = RwSignal::new(false);
    let receipt = Receipt::<Change>::new(move |v| completed.run(v));
    let locked = receipt.clone();
    let disabled = Signal::derive(move || locked.locked());
    let submit = receipt.clone();
    let submitting = context.clone();
    view! {<section class="panel"><h2>"Remove access entry"</h2><p>{format!("Delete {label}? This permanently removes the entry. Deleting a group also removes its memberships and grants. Identity deletion may be refused while native records refer to it.")}</p><label><input type="checkbox" disabled=move||disabled.get() prop:checked=move||confirmed.get() on:change=move|e|confirmed.set(event_target_checked(&e))/>"I confirm this access change"</label><button class="danger" disabled=move||disabled.get()||!confirmed.get() on:click=move|_|{if confirmed.get_untracked(){submit.submit(submitting.clone(),generation,Change::Delete(entry.clone()));}}>"Delete access entry"</button><Feedback form=receipt context=context generation=generation dirty=Signal::derive(||false)/></section>}
}
