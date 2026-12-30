use super::{Preferences, Profile, invoke};
use crate::{browser, transport::UiError};
use leptos::{prelude::*, task::spawn_local};

#[component]
pub fn Connections(preferences: Preferences) -> impl IntoView {
    let entries = RwSignal::new(preferences.profiles);
    let label = RwSignal::new(String::new());
    let endpoint = RwSignal::new(String::new());
    let local = RwSignal::new(false);
    let callback = RwSignal::new(String::new());
    let editing = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    view! {
        <main class="startup"><section class="panel login-panel">
            <p class="eyebrow">"OPENMIS DESKTOP"</p><h1>"Choose your workspace"</h1>
            <p class="lead">"Connect to an OpenMIS server using the address provided by your organization."</p>
            {move || error.get().map(|message| view! {<p class="error" role="alert">{message}</p>})}
            <div aria-label="Saved workspaces">{move || entries.get().into_iter().map(|profile| {
                let id = profile.id.clone();
                let title=profile.label.clone();
                let edit_title=format!("Edit {}",profile.label);
                view! {<div><button class="provider" disabled=move || busy.get() on:click=move |_| {
                    busy.set(true); error.set(None); let id=id.clone();
                    spawn_local(async move {
                        let result: Result<Profile, UiError> = invoke("desktop_select_profile", &serde_json::json!({"id": id})).await;
                        match result { Ok(_) => { let _=browser::navigate("/"); }, Err(e) => {error.set(Some(e.message().into())); busy.set(false);} }
                    });
                }>{title}</button>
                <button disabled=move||busy.get() on:click=move|_| {
                    editing.set(Some(profile.id.clone())); label.set(profile.label.clone()); endpoint.set(profile.api_base.clone());
                    local.set(profile.allow_loopback_http); callback.set(profile.login_callback.clone().unwrap_or_default()); error.set(None);
                }>{edit_title}</button></div>}
            }).collect_view()}</div>
            <h2>{move||if editing.get().is_some(){"Edit workspace"}else{"Add a workspace"}}</h2>
            <form on:submit=move |event| {
                event.prevent_default(); if busy.get_untracked() {return;}
                busy.set(true); error.set(None);
                let id=match editing.get_untracked().map(Ok).unwrap_or_else(browser::random_key){Ok(id)=>id,Err(e)=>{error.set(Some(e.message().into()));busy.set(false);return;}};
                let login_callback=callback.get_untracked().trim().to_owned();
                let profile=Profile{id,label:label.get_untracked().trim().into(),api_base:endpoint.get_untracked().trim().into(),allow_loopback_http:local.get_untracked(),login_callback:(!login_callback.is_empty()).then_some(login_callback)};
                spawn_local(async move {
                    let result:Result<(),UiError>=invoke("desktop_save_profile",&serde_json::json!({"profile":profile})).await;
                    match result {Ok(())=>{entries.update(|profiles| {
                        if let Some(old)=profiles.iter_mut().find(|old|old.id==profile.id){*old=profile;}else{profiles.push(profile);}
                    });editing.set(None);label.set(String::new());endpoint.set(String::new());callback.set(String::new());local.set(false);},Err(e)=>error.set(Some(e.message().into()))}
                    busy.set(false);
                });
            }>
                <label for="workspace-label">"Workspace name"</label><input id="workspace-label" required=true maxlength="256" disabled=move||busy.get() prop:value=move||label.get() on:input=move|event|label.set(event_target_value(&event))/>
                <label for="workspace-address">"Server API address"</label><input id="workspace-address" type="url" required=true maxlength="2048" aria-describedby="workspace-address-help" disabled=move||busy.get() prop:value=move||endpoint.get() on:input=move|event|endpoint.set(event_target_value(&event))/>
                <p id="workspace-address-help">"Use the HTTPS address ending in /api/v1/."</p>
                <label><input type="checkbox" disabled=move||busy.get() prop:checked=move||local.get() on:change=move|event|local.set(event_target_checked(&event))/>"Allow HTTP for a server on this computer"</label>
                <label for="workspace-callback">"Browser sign-in return address (optional)"</label>
                <input id="workspace-callback" type="url" maxlength="2048" aria-describedby="workspace-callback-help" disabled=move||busy.get() prop:value=move||callback.get() on:input=move|event|callback.set(event_target_value(&event))/>
                <p id="workspace-callback-help">"For browser sign-in, use the exact local return address supplied by your administrator. Leave this blank when using a user name and password."</p>
                <button type="submit" disabled=move||busy.get()>"Save workspace"</button>
                <Show when=move||editing.get().is_some()><button type="button" disabled=move||busy.get() on:click=move|_|{
                    editing.set(None);label.set(String::new());endpoint.set(String::new());callback.set(String::new());local.set(false);error.set(None);
                }>"Cancel editing"</button></Show>
            </form>
        </section></main>
    }
}
