use crate::{app::Context, browser, transport::UiError};
use leptos::{prelude::*, task::spawn_local};
use openmis_contracts::{dto, values::Presence};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use wasm_bindgen::JsValue;

const PENDING: &str = "openmis.pending_login";
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Pending {
    challenge_id: String,
    state: String,
}
fn redirect(context: &Context, challenge: dto::LoginChallenge) -> Result<(), UiError> {
    let Presence::Present(target) = challenge.authorization_url else {
        return Err(UiError::Protocol);
    };
    let url = url::Url::parse(&target).map_err(|_| UiError::Protocol)?;
    let local = url.host_str().is_some_and(|host| {
        host == "localhost"
            || host
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback())
    });
    if !(url.scheme() == "https"
        || (context.bootstrap.allow_loopback_http && url.scheme() == "http" && local))
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(UiError::Protocol);
    }
    let states: Vec<_> = url
        .query_pairs()
        .filter(|(key, _)| key == "state")
        .collect();
    if states.len() != 1 || states[0].1.is_empty() || states[0].1.len() > 512 {
        return Err(UiError::Protocol);
    }
    let pending = Pending {
        challenge_id: challenge.challenge_id.0,
        state: states[0].1.to_string(),
    };
    browser::window()?
        .session_storage()
        .map_err(|_| UiError::Configuration)?
        .ok_or(UiError::Configuration)?
        .set_item(
            PENDING,
            &serde_json::to_string(&pending).map_err(|_| UiError::Protocol)?,
        )
        .map_err(|_| UiError::Configuration)?;
    browser::navigate(&target)
}
pub async fn complete_redirect(context: &Context) -> Result<(), UiError> {
    let window = browser::window()?;
    let url = url::Url::parse(
        &window
            .location()
            .href()
            .map_err(|_| UiError::Configuration)?,
    )
    .map_err(|_| UiError::Configuration)?;
    // Remove the authorization response from browser history before any network
    // request. PKCE, nonce and authoritative redirect checks remain server-owned.
    window
        .history()
        .map_err(|_| UiError::Configuration)?
        .replace_state_with_url(
            &JsValue::NULL,
            "",
            Some(&context.bootstrap.login_redirect_path),
        )
        .map_err(|_| UiError::Configuration)?;
    let storage = window
        .session_storage()
        .map_err(|_| UiError::Configuration)?
        .ok_or(UiError::Configuration)?;
    let saved = storage
        .get_item(PENDING)
        .map_err(|_| UiError::Configuration)?
        .ok_or(UiError::Protocol)?;
    if saved.len() > 2048 || url.query().unwrap_or_default().len() > 8192 {
        return Err(UiError::Protocol);
    }
    let pending: Pending = serde_json::from_str(&saved).map_err(|_| UiError::Protocol)?;
    let mut response = BTreeMap::new();
    for (key, value) in url.query_pairs() {
        if response
            .insert(key.into_owned(), value.into_owned())
            .is_some()
        {
            return Err(UiError::Protocol);
        }
    }
    if response.get("state") != Some(&pending.state)
        || !response.contains_key("code")
        || response.contains_key("error")
    {
        return Err(UiError::Protocol);
    }
    context
        .client
        .complete_session(&dto::CompleteSessionRequest {
            challenge_id: dto::Id(pending.challenge_id),
            provider_response: Presence::Present(response),
        })
        .await?;
    storage
        .remove_item(PENDING)
        .map_err(|_| UiError::Configuration)?;
    Ok(())
}
async fn begin_browser_login(
    context: &Context,
    provider: String,
) -> Result<Option<dto::LoginChallenge>, UiError> {
    if crate::desktop::available() {
        crate::desktop::invoke::<()>("desktop_sign_in", &serde_json::json!({"provider":provider}))
            .await?;
        return Ok(None);
    }
    let page = browser::window()?
        .location()
        .href()
        .map_err(|_| UiError::Configuration)?;
    let redirect_uri = url::Url::parse(&page)
        .map_err(|_| UiError::Configuration)?
        .join(&context.bootstrap.login_redirect_path)
        .map_err(|_| UiError::Configuration)?
        .to_string();
    match context
        .client
        .create_session(&dto::CreateSessionRequest {
            provider_id: provider,
            mode: dto::CreateSessionRequestMode::BrowserRedirect,
            user_name: Presence::Missing,
            password: Presence::Missing,
            redirect_uri: Presence::Present(redirect_uri),
            session_mode: dto::CreateSessionRequestSessionMode::Cookie,
        })
        .await?
    {
        dto::SessionInitiation::Variant2(challenge) => Ok(Some(challenge)),
        dto::SessionInitiation::Variant1(_) => Ok(None),
    }
}
#[component]
pub fn Login(message: Option<String>) -> impl IntoView {
    let context = use_context::<Context>().expect("application context");
    let providers = RwSignal::new(None::<Result<dto::AuthProviderList, UiError>>);
    let selected = RwSignal::new(None::<String>);
    let username = RwSignal::new(String::new());
    let password = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let browser_pending = RwSignal::new(false);
    let error = RwSignal::new(message);
    let load = context.clone();
    Effect::new(move || {
        let context = load.clone();
        let generation = context.generation();
        spawn_local(async move {
            let result = context.client.list_auth_providers().await;
            if context.current(generation) {
                providers.set(Some(result));
            }
        });
    });
    let choose = context.clone();
    let submit = context.clone();
    view! {<section class="panel login-panel"><p class="eyebrow">"WELCOME TO OPENMIS"</p><h1>"Sign in to your workspace"</h1><p class="lead">"Use your organization’s account to access your research."</p>
        {move||error.get().map(|message|view!{<div class="error" role="alert">{message}</div>})}
        {move||match providers.get(){None=>view!{<p role="status">"Loading sign-in options…"</p>}.into_any(),Some(Err(error))=>view!{<p role="alert">{error.message().to_owned()}</p><a class="button" href="/login">"Try again"</a>}.into_any(),Some(Ok(list))=>{
            if list.items.is_empty(){view!{<div class="empty-state"><h2>"Sign-in is unavailable"</h2><p>"Contact your installation administrator to arrange access."</p></div>}.into_any()}else{
                list.items.into_iter().map(|provider|{
                    let id=provider.id.0.clone();let browser_login=provider.modes.contains(&dto::AuthProviderModesItem::BrowserRedirect);let credentials=provider.modes.contains(&dto::AuthProviderModesItem::Credentials);let context=choose.clone();
                    view!{<button class="provider" disabled=move||busy.get() || (!browser_login && !credentials) on:click=move |_|{
                        if busy.get_untracked(){return;}error.set(None);
                        if !browser_login {selected.set(Some(id.clone()));return;}
                        busy.set(true);browser_pending.set(crate::desktop::available());let context=context.clone();let id=id.clone();let generation=context.generation();
                        spawn_local(async move {
                            let result=begin_browser_login(&context,id).await;
                            if !context.current(generation){return;}
                            browser_pending.set(false);
                            let result=match result {Ok(Some(challenge))=>redirect(&context,challenge),Ok(None)=>{context.load_session();Ok(())},Err(error)=>Err(error)};
                            if let Err(failure)=result {error.set(Some(failure.message().into()));busy.set(false);}
                        });
                    }>{format!("Continue with {}",provider.label)}<span aria-hidden="true">" →"</span></button>}
                }).collect_view().into_any()
            }
        }}}
        <Show when=move||browser_pending.get()>
            <p role="status">"Continue signing in in your browser, then return to OpenMIS."</p>
            <button type="button" on:click=move|_|spawn_local(async move {
                if let Err(failure)=crate::desktop::invoke::<()>("desktop_cancel_sign_in",&serde_json::json!({})).await {
                    error.set(Some(failure.message().into()));
                }
            })>"Cancel sign-in"</button>
        </Show>
        <Show when=move||selected.get().is_some()>
            <form on:submit={let context=submit.clone();move|event|{
                event.prevent_default();if busy.get_untracked(){return;}let Some(id)=selected.get_untracked()else{return;};busy.set(true);error.set(None);
                let request=dto::CreateSessionRequest{provider_id:id,mode:dto::CreateSessionRequestMode::Credentials,user_name:Presence::Present(username.get_untracked()),password:Presence::Present(password.get_untracked()),redirect_uri:Presence::Missing,session_mode:dto::CreateSessionRequestSessionMode::Cookie};password.set(String::new());
                let context=context.clone();let generation=context.generation();spawn_local(async move {
                    let result=context.client.create_session(&request).await;
                    if !context.current(generation){return;}
                    match result {Ok(dto::SessionInitiation::Variant1(_))=>context.load_session(),Ok(_)=>error.set(Some(UiError::Protocol.message().into())),Err(failure)=>error.set(Some(failure.message().into()))}busy.set(false);
                });
            }}>
                <label for="username">"User name"</label><input id="username" name="username" autocomplete="username" required=true disabled=move||busy.get() prop:value=move||username.get() on:input=move|event|username.set(event_target_value(&event))/>
                <label for="password">"Password"</label><input id="password" name="password" type="password" autocomplete="current-password" required=true disabled=move||busy.get() prop:value=move||password.get() on:input=move|event|password.set(event_target_value(&event))/>
                <button type="submit" disabled=move||busy.get()>{move||if busy.get(){"Signing in…"}else{"Sign in"}}</button>
            </form>
        </Show>
        <p class="login-note">"Access is managed by your organization. If you need an account, contact your installation administrator."</p>
    </section>}
}
