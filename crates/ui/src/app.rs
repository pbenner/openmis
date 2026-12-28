use crate::{
    browser::{self, BrowserTransport},
    state::{ReadySession, Route, SessionGate},
    transport::{Client, Endpoint, HttpRequest, Transport, UiError},
};
use leptos::{prelude::*, task::spawn_local};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bootstrap {
    pub api_base: String,
    pub login_redirect_path: String,
    pub allow_loopback_http: bool,
}
#[derive(Clone)]
pub enum Phase {
    Loading,
    SignedOut(Option<String>),
    Ready(Box<ReadySession>),
    Error(UiError),
}
#[derive(Clone)]
pub struct Context {
    pub client: Client,
    pub phase: RwSignal<Phase>,
    pub gate: Arc<Mutex<SessionGate>>,
    pub bootstrap: Bootstrap,
}
impl Context {
    pub fn generation(&self) -> u64 {
        self.gate.lock().expect("session gate").begin()
    }
    pub fn current(&self, id: u64) -> bool {
        self.gate.lock().is_ok_and(|gate| gate.current(id))
    }
    pub fn expired(&self) {
        self.gate.lock().expect("session gate").invalidate();
        self.client.forget_session();
        self.phase.set(Phase::SignedOut(Some(
            UiError::SessionExpired.message().into(),
        )));
    }
    pub fn load_session(&self) {
        let context = self.clone();
        let generation = self.generation();
        self.phase.set(Phase::Loading);
        spawn_local(async move {
            let result = async {
                let session = context.client.get_session().await?;
                let capabilities = context.client.get_capabilities().await?;
                ReadySession::negotiate(session, capabilities)
            }
            .await;
            if !context.current(generation) {
                return;
            }
            context.phase.set(match result {
                Ok(ready) => Phase::Ready(Box::new(ready)),
                Err(error) if error.unauthenticated() => Phase::SignedOut(None),
                Err(error) => Phase::Error(error),
            });
        });
    }
    pub fn logout(&self) {
        let context = self.clone();
        let generation = self.generation();
        self.phase.set(Phase::Loading);
        spawn_local(async move {
            let result = context.client.delete_session().await;
            if !context.current(generation) {
                return;
            }
            context.phase.set(match result {
                Ok(()) => Phase::SignedOut(None),
                Err(error) if error.unauthenticated() => Phase::SignedOut(None),
                Err(error) => Phase::Error(error),
            });
        });
    }
}
#[wasm_bindgen]
pub async fn start() -> Result<(), JsValue> {
    let result=async {
        let window=browser::window()?;let page=window.location().href().map_err(|_|UiError::Configuration)?;
        let url=url::Url::parse(&page).map_err(|_|UiError::Configuration)?;
        let transport=Arc::new(BrowserTransport::new(&page,15_000,8)?);
        let response=transport.send(HttpRequest{method:"GET",url:url.join("/ui-bootstrap.json").map_err(|_|UiError::Configuration)?.into(),headers:BTreeMap::new(),body:None}).await?;
        if response.status!=200 || response.body.len()>16_384 {return Err(UiError::Configuration);}
        let bootstrap:Bootstrap=serde_json::from_str(&response.body).map_err(|_|UiError::Configuration)?;
        if !bootstrap.login_redirect_path.starts_with('/') || bootstrap.login_redirect_path.starts_with("//") || bootstrap.login_redirect_path.contains(['?','#','\\']) {return Err(UiError::Configuration);}
        let endpoint=Endpoint::new(&bootstrap.api_base,&page,bootstrap.allow_loopback_http)?;
        let route=if url.path()==bootstrap.login_redirect_path {Route::LoginCallback}else{Route::parse(url.path())};
        let root=window.document().and_then(|d|d.get_element_by_id("app")).ok_or(UiError::Configuration)?;
        root.set_text_content(None);
        let root=root.dyn_into::<web_sys::HtmlElement>().map_err(|_|UiError::Configuration)?;
        let client=Client::new(endpoint,transport);
        leptos::mount::mount_to(root,move||view!{<App client=client.clone() bootstrap=bootstrap.clone() route=route.clone()/>}).forget();
        Ok::<(),UiError>(())
    }.await;
    result.map_err(|error| JsValue::from_str(error.message()))
}
#[component]
pub fn App(client: Client, bootstrap: Bootstrap, route: Route) -> impl IntoView {
    let phase = RwSignal::new(Phase::Loading);
    let context = Context {
        client,
        phase,
        gate: Arc::new(Mutex::new(SessionGate::default())),
        bootstrap,
    };
    provide_context(context.clone());
    let startup = context.clone();
    let callback = route == Route::LoginCallback;
    Effect::new(move || {
        if callback {
            let context = startup.clone();
            let generation = context.generation();
            spawn_local(async move {
                let result = crate::pages::login::complete_redirect(&context).await;
                if !context.current(generation) {
                    return;
                }
                match result {
                    Ok(()) => context.load_session(),
                    Err(error) => context
                        .phase
                        .set(Phase::SignedOut(Some(error.message().into()))),
                }
            });
        } else {
            startup.load_session();
        }
    });
    let signout = context.clone();
    let retry = context.clone();
    let home_current = matches!(route, Route::Home | Route::Login | Route::LoginCallback);
    let operations_current = matches!(route, Route::Operations | Route::Operation(_));
    let compatibility_current = matches!(route, Route::Compatibility | Route::Handover(_));
    view! {
        <a class="skip-link" href="#main">"Skip to content"</a>
        <header class="topbar"><a class="brand" href="/" aria-label="OpenMIS home"><span class="brand-mark" aria-hidden="true">"O"</span>"OpenMIS"</a>
            <div class="account">{move||match phase.get(){Phase::Ready(ready)=>Some(view!{<span>{ready.session.identity.display_name}</span><button class="quiet" on:click={let context=signout.clone();move |_|context.logout()}>"Sign out"</button>}),_=>None}}</div>
        </header>
        <div class="workspace">
            <nav class="sidebar" aria-label="Main navigation"><p class="nav-label">"WORKSPACE"</p><a href="/" aria-current=home_current.then_some("page")>"Overview"</a>
                {move||match phase.get(){Phase::Ready(ready) if ready.supports("list_operations")=>Some(view!{<a href="/operations" aria-current=operations_current.then_some("page")>"Operations"</a>}),_=>None}}
                {move||match phase.get(){Phase::Ready(ready) if ready.supports("get_compatibility")=>Some(view!{<a href="/compatibility" aria-current=compatibility_current.then_some("page")>"Compatibility"</a>}),_=>None}}
                <p class="sidebar-note">"Research, connected."</p>
            </nav>
            <main id="main" tabindex="-1">
                {move||match phase.get() {
                    Phase::Loading=>view!{<section class="panel loading" role="status" aria-live="polite"><span class="spinner" aria-hidden="true"></span><h1>"Connecting to your workspace"</h1><p>"Checking your session and available tools…"</p></section>}.into_any(),
                    Phase::SignedOut(message)=>view!{<crate::pages::login::Login message=message/>}.into_any(),
                    Phase::Error(error)=>view!{<section class="panel"><p class="eyebrow">"CONNECTION"</p><h1>"Your workspace is unavailable"</h1><p role="alert">{error.message().to_owned()}</p><button on:click={let context=retry.clone();move |_|context.load_session()}>"Try again"</button></section>}.into_any(),
                    Phase::Ready(ready)=>match route.clone(){
                        Route::Home|Route::Login|Route::LoginCallback=>view!{<Overview ready=*ready/>}.into_any(),
                        Route::Compatibility if ready.supports("get_compatibility")=>view!{<crate::pages::compatibility::Compatibility ready=*ready/>}.into_any(),
                        Route::Handover(id) if ready.supports("get_handover")=>view!{<crate::pages::handover::Handover id=id can_update=ready.supports("update_handover")/>}.into_any(),
                        Route::Operations if ready.supports("list_operations")=>view!{<crate::pages::operations::Operations/>}.into_any(),
                        Route::Operation(id) if ready.supports("get_operation")=>view!{<crate::pages::operations::OperationStatus id=id can_cancel=ready.supports("cancel_operation")/>}.into_any(),
                        _=>view!{<section class="panel"><h1>"This page is unavailable"</h1><p>"It may not be available on this server or for your account."</p><a class="button" href="/">"Back to overview"</a></section>}.into_any(),
                    }
                }}
            </main>
        </div>
    }
}
#[component]
fn Overview(ready: ReadySession) -> impl IntoView {
    use openmis_contracts::dto::CapabilitiesWriteMode;
    let operations = ready.supports("list_operations");
    view! {<div class="page-heading"><p class="eyebrow">"YOUR WORKSPACE"</p><h1>"Research starts here."</h1><p>"Keep track of your data and ongoing work in one place."</p></div>
        {match ready.capabilities.write_mode {CapabilitiesWriteMode::Enabled=>None,CapabilitiesWriteMode::ReadOnly=>Some(view!{<div class="notice"><strong>"Read-only access"</strong><p>"Changes are currently unavailable on this installation."</p></div>}),CapabilitiesWriteMode::Blocked=>Some(view!{<div class="notice"><strong>"Changes are temporarily paused"</strong><p>"Ongoing work may still be recovering. Check its operation status before retrying."</p></div>})}}
        <div class="card-grid"><section class="panel"><span class="card-symbol" aria-hidden="true">"↗"</span><h2>"Operations"</h2><p>"Follow accepted changes, review outcomes and find work that needs attention."</p>{if operations{view!{<a class="button" href="/operations">"View operations"</a>}.into_any()}else{view!{<p class="muted">"Operation history is unavailable on this server."</p>}.into_any()}}</section>
        <section class="panel"><span class="card-symbol" aria-hidden="true">"◇"</span><h2>"Your account"</h2><p class="identity-name">{ready.session.identity.display_name}</p><p class="muted">{ready.session.identity.user_name}</p><p>"Your permissions determine which research and tools you can access."</p></section></div>
        <section class="empty-state"><h2>"Research browsing is unavailable on this server"</h2><p>"Contact your installation administrator if you expected to see your research collections."</p></section>
    }
}
