use super::mutation::Change;
use crate::{
    access::{Entry, IdentityEdit},
    app::Context,
    components::receipt::{Feedback, Receipt},
};
use leptos::prelude::*;
use openmis_contracts::{
    dto,
    values::{Nullable, Presence},
};
#[component]
pub(super) fn IdentityForm(
    original: Option<dto::Identity>,
    context: Context,
    generation: u64,
    completed: Callback<Option<Entry>>,
) -> impl IntoView {
    let existing = original.clone().map(IdentityEdit::new);
    let creating = original.is_none();
    let name = RwSignal::new(
        original
            .as_ref()
            .map(|v| v.user_name.clone())
            .unwrap_or_default(),
    );
    let display = RwSignal::new(
        original
            .as_ref()
            .map(|v| v.display_name.clone())
            .unwrap_or_default(),
    );
    let email = RwSignal::new(
        existing
            .as_ref()
            .map(|v| v.email.clone())
            .unwrap_or_default(),
    );
    let email_changed = RwSignal::new(false);
    let active = RwSignal::new(original.as_ref().is_none_or(|v| v.active));
    let provider = RwSignal::new(String::new());
    let subject = RwSignal::new(String::new());
    let receipt = Receipt::<Change>::new(move |result| completed.run(result));
    let error = receipt.error;
    let locked = receipt.clone();
    let disabled = Signal::derive(move || locked.locked());
    let submit = receipt.clone();
    let submitting = context.clone();
    let original = StoredValue::new(original);
    view! {<section class="panel"><h2>{if creating{"Add identity"}else{"Edit identity"}}</h2>
        <p>{if creating{"The external sign-in account must already have an administrator-configured mapping. Adding an identity grants no permissions."}else{"Only changed fields are sent. Deactivating an identity ends its access on the next authenticated request."}}</p>
        <form on:submit=move|event|{event.prevent_default();if submit.locked(){return;}
            if display.get_untracked().trim().is_empty(){error.set(Some("Enter a display name.".into()));return;}
            let change=if let Some(original)=original.get_value(){
                let mut edit=IdentityEdit::new(original.clone());edit.display_name=display.get_untracked();edit.active=active.get_untracked();edit.email=email.get_untracked();edit.email_changed=email_changed.get_untracked();
                let patch=match edit.patch(){Ok(v)=>v,Err(e)=>{error.set(Some(e.into()));return;}};
                if patch.display_name.is_missing()&&patch.active.is_missing()&&patch.email.is_missing(){error.set(Some("Change a profile field before saving.".into()));return;}
                Change::UpdateIdentity(original,patch)
            }else{
                if name.get_untracked().trim().is_empty()||provider.get_untracked().trim().is_empty()||subject.get_untracked().trim().is_empty(){error.set(Some("Enter the username, sign-in provider and external subject.".into()));return;}
                Change::CreateIdentity(dto::CreateIdentityRequest{user_name:name.get_untracked(),display_name:display.get_untracked(),provider_id:provider.get_untracked(),provider_subject:subject.get_untracked(),email:if email.get_untracked().is_empty(){Presence::Missing}else{Presence::Present(Nullable::Value(email.get_untracked()))}})
            };submit.submit(submitting.clone(),generation,change);
        }><fieldset disabled=move||disabled.get()><label for="access-username">"Username"</label><input id="access-username" disabled=!creating prop:value=move||name.get() on:input=move|e|name.set(event_target_value(&e)) required maxlength="256"/>
        <label for="access-display-name">"Display name"</label><input id="access-display-name" prop:value=move||display.get() on:input=move|e|display.set(event_target_value(&e)) required maxlength="4096"/>
        <label for="access-email">"Email address"</label><input id="access-email" type=move||if creating||email_changed.get(){"email"}else{"text"} prop:value=move||email.get() on:input=move|e|{email.set(event_target_value(&e));email_changed.set(true);} maxlength="320"/><p class="muted">"Leave an existing value unchanged to preserve it. Clear this field to remove the email address."</p>
        {creating.then(||view!{<label for="access-provider">"Sign-in provider identifier"</label><input id="access-provider" prop:value=move||provider.get() on:input=move|e|provider.set(event_target_value(&e)) required/><label for="access-subject">"External account subject"</label><input id="access-subject" prop:value=move||subject.get() on:input=move|e|subject.set(event_target_value(&e)) required/>})}
        {(!creating).then(||view!{<label><input type="checkbox" prop:checked=move||active.get() on:change=move|e|active.set(event_target_checked(&e))/>"Identity active"</label>})}
        <button type="submit">{if creating{"Add identity"}else{"Save identity"}}</button></fieldset></form>
        <Feedback form=receipt context=context generation=generation dirty=Signal::derive(||false)/>
    </section>}
}
