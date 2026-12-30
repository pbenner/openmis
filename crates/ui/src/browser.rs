//! Browser-only fetch and navigation. Native desktop integration replaces this
//! transport, keeping authentication and file credentials outside the shared UI.
use crate::transport::{
    HttpBytesRequest, HttpBytesResponse, HttpRequest, HttpResponse, Transport, UiError,
};
use js_sys::{Reflect, Uint8Array};
use std::{
    cell::Cell,
    collections::BTreeMap,
    future::Future,
    pin::Pin,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};
use wasm_bindgen::{JsCast, JsValue, closure::Closure};
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    AbortController, Headers, ReadableStreamDefaultReader, Request, RequestCredentials,
    RequestInit, RequestMode, RequestRedirect, Response,
};

pub struct BrowserTransport {
    origin: String,
    timeout_ms: i32,
    max_in_flight: usize,
    in_flight: Arc<AtomicUsize>,
}
impl BrowserTransport {
    pub fn new(page: &str, timeout_ms: i32, max_in_flight: usize) -> Result<Self, UiError> {
        if !(100..=60_000).contains(&timeout_ms) || !(1..=32).contains(&max_in_flight) {
            return Err(UiError::Configuration);
        }
        let url = url::Url::parse(page).map_err(|_| UiError::Configuration)?;
        if !matches!(url.scheme(), "http" | "https") {
            return Err(UiError::Configuration);
        }
        Ok(Self {
            origin: url.origin().ascii_serialization(),
            timeout_ms,
            max_in_flight,
            in_flight: Arc::new(AtomicUsize::new(0)),
        })
    }
}
struct RequestSlot(Arc<AtomicUsize>);
impl Drop for RequestSlot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}
struct Deadline {
    controller: AbortController,
    id: i32,
    _callback: Closure<dyn FnMut()>,
    expired: Rc<Cell<bool>>,
}
impl Deadline {
    fn new(milliseconds: i32) -> Result<Self, UiError> {
        let controller = AbortController::new().map_err(|_| UiError::Network)?;
        let expired = Rc::new(Cell::new(false));
        let flag = expired.clone();
        let abort = controller.clone();
        let callback = Closure::new(move || {
            flag.set(true);
            abort.abort();
        });
        let id = window()?
            .set_timeout_with_callback_and_timeout_and_arguments_0(
                callback.as_ref().unchecked_ref(),
                milliseconds,
            )
            .map_err(|_| UiError::Network)?;
        Ok(Self {
            controller,
            id,
            _callback: callback,
            expired,
        })
    }
    fn error(&self) -> UiError {
        if self.expired.get() {
            UiError::Timeout
        } else {
            UiError::Network
        }
    }
}
impl Drop for Deadline {
    fn drop(&mut self) {
        self.controller.abort();
        if let Some(window) = web_sys::window() {
            window.clear_timeout_with_handle(self.id);
        }
    }
}
impl Transport for BrowserTransport {
    fn send(
        &self,
        request: HttpRequest,
    ) -> Pin<Box<dyn Future<Output = Result<HttpResponse, UiError>>>> {
        let timeout = request.response_budget.timeout_ms(self.timeout_ms);
        let max_bytes = request.response_budget.max_bytes();
        let request = HttpBytesRequest {
            method: request.method,
            url: request.url,
            headers: request.headers,
            body: request.body.map(String::into_bytes),
            success_status: 0,
        };
        let future = self.fetch(request, timeout, max_bytes);
        Box::pin(async move {
            let response = future.await?;
            Ok(HttpResponse {
                status: response.status,
                headers: response.headers,
                body: String::from_utf8(response.body).map_err(|_| UiError::Protocol)?,
            })
        })
    }
    fn send_bytes(
        &self,
        request: HttpBytesRequest,
    ) -> Pin<Box<dyn Future<Output = Result<HttpBytesResponse, UiError>>>> {
        self.fetch(request, 60_000, crate::transfers::CHUNK_BYTES as usize)
    }
}
impl BrowserTransport {
    fn fetch(
        &self,
        request: HttpBytesRequest,
        timeout: i32,
        max_bytes: usize,
    ) -> Pin<Box<dyn Future<Output = Result<HttpBytesResponse, UiError>>>> {
        let origin = self.origin.clone();
        let count = self.in_flight.clone();
        let limit = self.max_in_flight;
        Box::pin(async move {
            count
                .try_update(Ordering::SeqCst, Ordering::SeqCst, |value| {
                    (value < limit).then_some(value + 1)
                })
                .map_err(|_| UiError::Busy)?;
            let _slot = RequestSlot(count);
            let url = url::Url::parse(&request.url).map_err(|_| UiError::Configuration)?;
            if url.origin().ascii_serialization() != origin
                || !url.username().is_empty()
                || url.password().is_some()
            {
                return Err(UiError::Configuration);
            }
            let deadline = Deadline::new(timeout)?;
            let options = RequestInit::new();
            options.set_method(request.method);
            options.set_credentials(RequestCredentials::SameOrigin);
            // The URL origin is checked above and redirects remain forbidden.
            // Fetch's non-CORS mode can turn Origin into "null" under the
            // application's no-referrer policy, breaking strict CSRF checks in
            // Firefox. CORS mode preserves Origin without exposing a Referer.
            options.set_mode(RequestMode::Cors);
            options.set_redirect(RequestRedirect::Error);
            options.set_signal(Some(&deadline.controller.signal()));
            let headers = Headers::new().map_err(|_| UiError::Protocol)?;
            for (key, value) in request.headers {
                headers.set(&key, &value).map_err(|_| UiError::Protocol)?;
            }
            options.set_headers_headers(&headers);
            if let Some(body) = request.body {
                options.set_body(&Uint8Array::from(body.as_slice()));
            }
            let expected = request.success_status;
            let request = Request::new_with_str_and_init(&request.url, &options)
                .map_err(|_| UiError::Protocol)?;
            let response: Response = JsFuture::from(window()?.fetch_with_request(&request))
                .await
                .map_err(|_| deadline.error())?
                .dyn_into()
                .map_err(|_| UiError::Protocol)?;
            if expected != 0
                && (200..300).contains(&response.status())
                && response.status() != expected
            {
                return Err(UiError::Protocol);
            }
            let max_bytes = if expected != 0 && !(200..300).contains(&response.status()) {
                max_bytes.min(65_536)
            } else {
                max_bytes
            };
            let mut headers = BTreeMap::new();
            for name in [
                "x-csrf-token",
                "etag",
                "location",
                "content-type",
                "retry-after",
                "content-range",
                "content-length",
                "x-content-sha256",
                "accept-ranges",
            ] {
                if let Some(value) = response
                    .headers()
                    .get(name)
                    .map_err(|_| UiError::Protocol)?
                {
                    headers.insert(name.into(), value);
                }
            }
            if response
                .headers()
                .get("content-length")
                .map_err(|_| UiError::Protocol)?
                .and_then(|v| v.parse::<usize>().ok())
                .is_some_and(|n| n > max_bytes)
            {
                return Err(UiError::Capacity);
            }
            let mut bytes = Vec::new();
            if let Some(stream) = response.body() {
                let reader =
                    ReadableStreamDefaultReader::new(&stream).map_err(|_| UiError::Protocol)?;
                loop {
                    let chunk = JsFuture::from(reader.read())
                        .await
                        .map_err(|_| deadline.error())?;
                    if Reflect::get(&chunk, &"done".into())
                        .map_err(|_| UiError::Protocol)?
                        .as_bool()
                        == Some(true)
                    {
                        break;
                    }
                    let value =
                        Reflect::get(&chunk, &"value".into()).map_err(|_| UiError::Protocol)?;
                    let data = value
                        .dyn_into::<Uint8Array>()
                        .map_err(|_| UiError::Protocol)?;
                    if bytes.len() + data.length() as usize > max_bytes {
                        return Err(UiError::Capacity);
                    }
                    bytes.extend_from_slice(&data.to_vec());
                }
                reader.release_lock();
            }
            if deadline.expired.get() {
                return Err(UiError::Timeout);
            }
            Ok(HttpBytesResponse {
                status: response.status(),
                headers,
                body: bytes,
            })
        })
    }
}
pub fn window() -> Result<web_sys::Window, UiError> {
    web_sys::window().ok_or(UiError::Configuration)
}
pub fn navigate(path: &str) -> Result<(), UiError> {
    window()?
        .location()
        .set_href(path)
        .map_err(|_| UiError::Configuration)
}
/// Keep the current editor mounted after creation while making reload/back use
/// its durable identity. Callers provide an encoded application route.
pub fn replace_path(path: &str) -> Result<(), UiError> {
    window()?
        .history()
        .map_err(|_| UiError::Configuration)?
        .replace_state_with_url(&JsValue::NULL, "", Some(path))
        .map_err(|_| UiError::Configuration)
}
pub fn random_key() -> Result<String, UiError> {
    Ok(window()?
        .crypto()
        .map_err(|_| UiError::Configuration)?
        .random_uuid())
}
pub async fn delay(milliseconds: i32) -> Result<(), UiError> {
    let window = window()?;
    let promise = js_sys::Promise::new(&mut |resolve, reject| {
        let callback = Closure::once_into_js(move || {
            let _ = resolve.call0(&JsValue::UNDEFINED);
        });
        if window
            .set_timeout_with_callback_and_timeout_and_arguments_0(
                callback.unchecked_ref(),
                milliseconds,
            )
            .is_err()
        {
            let _ = reject.call0(&JsValue::UNDEFINED);
        }
    });
    JsFuture::from(promise)
        .await
        .map_err(|_| UiError::Network)?;
    Ok(())
}

/// Download a verified response as a local artifact; no external source is contacted.
pub fn download_json(json: &str, filename: &str) -> Result<(), UiError> {
    let options = web_sys::BlobPropertyBag::new();
    options.set_type("application/json");
    let parts = js_sys::Array::new();
    parts.push(&js_sys::Uint8Array::from(json.as_bytes()));
    let blob = web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &options)
        .map_err(|_| UiError::Protocol)?;
    let document = window()?.document().ok_or(UiError::Configuration)?;
    let anchor = document
        .create_element("a")
        .map_err(|_| UiError::Configuration)?
        .dyn_into::<web_sys::HtmlAnchorElement>()
        .map_err(|_| UiError::Configuration)?;
    let url = web_sys::Url::create_object_url_with_blob(&blob).map_err(|_| UiError::Protocol)?;
    anchor.set_href(&url);
    anchor.set_download(filename);
    anchor.click();
    leptos::task::spawn_local(async move {
        let _ = delay(1000).await;
        let _ = web_sys::Url::revoke_object_url(&url);
    });
    Ok(())
}

/// Native metadata exports use a chooser and re-fetch the exact selected content.
pub async fn download_metadata(
    context: &crate::app::Context,
    generation: u64,
    json: &str,
    source: crate::artifacts::MetadataSource,
) -> Result<(), UiError> {
    if !crate::desktop::available() {
        return download_json(json, source.filename());
    }
    use sha2::{Digest, Sha256};
    #[derive(serde::Deserialize)]
    struct Selection {
        handle: String,
    }
    let selected: Selection = crate::desktop::invoke(
        "desktop_choose_destination",
        &serde_json::json!({"name": source.filename()}),
    )
    .await?;
    if !context.current(generation) {
        let _ = crate::desktop::invoke::<()>(
            "desktop_discard_selection",
            &serde_json::json!({"handle": selected.handle}),
        )
        .await;
        return Err(UiError::Cancelled);
    }
    crate::desktop::invoke(
        "desktop_export_metadata",
        &serde_json::json!({
            "handle":selected.handle, "source": source,
            "expectedSha256":format!("{:x}", Sha256::digest(json.as_bytes())),
        }),
    )
    .await
}

/// Focus an existing labeled application control or error summary.
pub fn focus(id: &str) -> Result<(), UiError> {
    window()?
        .document()
        .and_then(|d| d.get_element_by_id(id))
        .ok_or(UiError::Configuration)?
        .dyn_into::<web_sys::HtmlElement>()
        .map_err(|_| UiError::Configuration)?
        .focus()
        .map_err(|_| UiError::Configuration)
}
