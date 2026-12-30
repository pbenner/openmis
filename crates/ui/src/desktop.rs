//! The same WASM asset detects the packaged native bridge at runtime. Tokens and
//! file payloads never enter this transport's replies.
mod profiles;
use crate::transport::{HttpRequest, HttpResponse, Transport, UiError};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{collections::BTreeMap, future::Future, pin::Pin};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

pub fn available() -> bool {
    web_sys::window().is_some_and(|window| {
        js_sys::Reflect::has(&window, &"__TAURI_INTERNALS__".into()).unwrap_or(false)
    })
}
pub async fn invoke<T: DeserializeOwned>(
    command: &str,
    args: &impl Serialize,
) -> Result<T, UiError> {
    let window = crate::browser::window()?;
    let bridge = js_sys::Reflect::get(&window, &"__TAURI_INTERNALS__".into())
        .map_err(|_| UiError::Configuration)?;
    let invoke = js_sys::Reflect::get(&bridge, &"invoke".into())
        .map_err(|_| UiError::Configuration)?
        .dyn_into::<js_sys::Function>()
        .map_err(|_| UiError::Configuration)?;
    let args = js_sys::JSON::parse(&serde_json::to_string(args).map_err(|_| UiError::Protocol)?)
        .map_err(|_| UiError::Protocol)?;
    let promise = invoke
        .call2(&bridge, &JsValue::from_str(command), &args)
        .map_err(|_| UiError::Network)?
        .dyn_into::<js_sys::Promise>()
        .map_err(|_| UiError::Protocol)?;
    let reply =
        JsFuture::from(promise)
            .await
            .map_err(|error| match error.as_string().as_deref() {
                Some("session_expired") => UiError::SessionExpired,
                Some("logout_incomplete") => UiError::LogoutIncomplete,
                Some("incompatible") => UiError::Incompatible,
                Some("capacity") => UiError::Capacity,
                Some("configuration") => UiError::Configuration,
                Some("credential_store") => UiError::CredentialStore,
                Some("login_callback_configuration") => UiError::LoginCallbackConfiguration,
                Some("cancelled") => UiError::Cancelled,
                Some("invalid_response") => UiError::Protocol,
                Some("file_unavailable")=>UiError::LocalFile("The selected file is unavailable, or the destination already exists. Select it again or choose a new destination name.".into()),
                Some("file_changed")=>UiError::LocalFile("The selected file changed. Select the original files again or start a new transfer.".into()),
                Some("invalid_range")=>UiError::LocalFile("The local file range no longer matches. Refresh the transfer before resuming.".into()),
                _ => UiError::Network,
            })?;
    let text = js_sys::JSON::stringify(&reply)
        .map_err(|_| UiError::Protocol)?
        .as_string()
        .ok_or(UiError::Protocol)?;
    serde_json::from_str(&text).map_err(|_| UiError::Protocol)
}
#[derive(Clone, Deserialize, Serialize)]
pub struct Profile {
    pub id: String,
    pub label: String,
    pub api_base: String,
    pub allow_loopback_http: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub login_callback: Option<String>,
}
#[derive(Clone, Deserialize)]
pub struct Preferences {
    pub profiles: Vec<Profile>,
    pub selected: Option<String>,
}
#[derive(Deserialize)]
struct Reply {
    status: u16,
    headers: BTreeMap<String, String>,
    body: String,
}
pub struct DesktopTransport;
impl Transport for DesktopTransport {
    fn send(
        &self,
        request: HttpRequest,
    ) -> Pin<Box<dyn Future<Output = Result<HttpResponse, UiError>>>> {
        Box::pin(async move {
            let reply: Reply = invoke("desktop_request", &serde_json::json!({"request": {
                "method": request.method, "url": request.url, "headers": request.headers, "body": request.body,
            }})).await?;
            if reply.body.len() > request.response_budget.max_bytes() {
                return Err(UiError::Capacity);
            }
            Ok(HttpResponse {
                status: reply.status,
                headers: reply.headers,
                body: reply.body,
            })
        })
    }
}
pub async fn mount(root: web_sys::HtmlElement, page: &str) -> Result<(), UiError> {
    use leptos::prelude::*;
    let preferences: Preferences = invoke("desktop_bootstrap", &serde_json::json!({})).await?;
    let url = url::Url::parse(page).map_err(|_| UiError::Configuration)?;
    let profile = preferences
        .selected
        .as_ref()
        .and_then(|id| preferences.profiles.iter().find(|p| &p.id == id))
        .cloned();
    if url.path() == "/profiles" || profile.is_none() {
        leptos::mount::mount_to(
            root,
            move || view! {<profiles::Connections preferences=preferences.clone()/>},
        )
        .forget();
    } else if let Some(profile) = profile {
        let endpoint =
            crate::transport::Endpoint::new(&profile.api_base, page, profile.allow_loopback_http)?;
        let client = crate::transport::Client::new(endpoint, std::sync::Arc::new(DesktopTransport));
        let bootstrap = crate::app::Bootstrap {
            api_base: profile.api_base,
            login_redirect_path: "/login/callback".into(),
            allow_loopback_http: profile.allow_loopback_http,
        };
        let route = crate::state::Route::parse(if url.path() == "/index.html" {
            "/"
        } else {
            url.path()
        });
        leptos::mount::mount_to(root, move || view! {<crate::app::App client=client.clone() bootstrap=bootstrap.clone() route=route.clone()/>}).forget();
    }
    Ok(())
}
