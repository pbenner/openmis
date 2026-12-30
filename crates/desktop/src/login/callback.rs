//! A single login response on an explicitly configured loopback address.
use crate::Error;
use axum::{
    Router,
    extract::{Request, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use std::{
    collections::BTreeMap,
    net::SocketAddr,
    sync::{Arc, Mutex},
};
use tokio::{net::TcpListener, sync::oneshot};
use url::Url;

#[derive(Clone, Debug)]
pub struct CallbackEndpoint {
    url: Url,
    address: SocketAddr,
}
impl CallbackEndpoint {
    pub fn parse(value: &str) -> Result<Self, Error> {
        let url = Url::parse(value).map_err(|_| Error::LoginCallbackConfiguration)?;
        let ip = match url.host() {
            Some(url::Host::Ipv4(ip)) if ip.is_loopback() => ip.into(),
            Some(url::Host::Ipv6(ip)) if ip.is_loopback() => ip.into(),
            _ => return Err(Error::LoginCallbackConfiguration),
        };
        let port = url
            .port()
            .filter(|port| *port >= 1024)
            .ok_or(Error::LoginCallbackConfiguration)?;
        if url.scheme() != "http"
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
            || value != url.as_str()
            || value.len() > 2048
        {
            return Err(Error::LoginCallbackConfiguration);
        }
        Ok(Self {
            url,
            address: SocketAddr::new(ip, port),
        })
    }
    pub fn url(&self) -> &str {
        self.url.as_str()
    }
    pub fn validate_response(
        &self,
        host: &str,
        path: &str,
        query: &str,
        state: &str,
    ) -> Result<BTreeMap<String, String>, Error> {
        if host != &self.url[url::Position::BeforeHost..url::Position::AfterPort]
            || path != self.url.path()
            || query.len() > 8192
            || state.is_empty()
        {
            return Err(Error::Forbidden);
        }
        let mut values = BTreeMap::new();
        for (key, value) in url::form_urlencoded::parse(query.as_bytes()) {
            if values
                .insert(key.into_owned(), value.into_owned())
                .is_some()
            {
                return Err(Error::Forbidden);
            }
        }
        if values.len() > 16 {
            return Err(Error::Forbidden);
        }
        if values.get("state").map(String::as_str) != Some(state) {
            return Err(Error::Forbidden);
        }
        if values.contains_key("error") && !values.contains_key("code") {
            return Err(Error::Cancelled);
        }
        if values.contains_key("error")
            || values
                .get("code")
                .is_none_or(|v| v.is_empty() || v.len() > 4096)
        {
            return Err(Error::Forbidden);
        }
        Ok(values)
    }
    pub async fn bind(&self) -> Result<TcpListener, Error> {
        TcpListener::bind(self.address)
            .await
            .map_err(|_| Error::LoginCallbackConfiguration)
    }
}
type LoginResponse = Result<BTreeMap<String, String>, Error>;
struct CallbackState {
    endpoint: CallbackEndpoint,
    expected_state: String,
    sender: Mutex<Option<oneshot::Sender<LoginResponse>>>,
}
pub struct CallbackServer {
    pub response: oneshot::Receiver<LoginResponse>,
    stop: Option<oneshot::Sender<()>>,
}
impl CallbackServer {
    pub fn start(
        listener: TcpListener,
        endpoint: CallbackEndpoint,
        expected_state: String,
    ) -> Self {
        let (sender, response) = oneshot::channel();
        let (stop, shutdown) = oneshot::channel();
        let state = Arc::new(CallbackState {
            endpoint,
            expected_state,
            sender: Mutex::new(Some(sender)),
        });
        let routes = Router::new().fallback(receive).with_state(state);
        tokio::spawn(async move {
            let _ = axum::serve(listener, routes)
                .with_graceful_shutdown(async {
                    let _ = shutdown.await;
                })
                .await;
        });
        Self {
            response,
            stop: Some(stop),
        }
    }
}
impl Drop for CallbackServer {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
    }
}
async fn receive(State(state): State<Arc<CallbackState>>, request: Request) -> Response {
    if request.method() != axum::http::Method::GET || request.headers().contains_key(header::ORIGIN)
    {
        return StatusCode::NOT_FOUND.into_response();
    }
    let Some(host) = request
        .headers()
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
    else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let result = state.endpoint.validate_response(
        host,
        request.uri().path(),
        request.uri().query().unwrap_or_default(),
        &state.expected_state,
    );
    if matches!(result, Err(Error::Forbidden)) {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let Ok(mut sender) = state.sender.lock() else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let Some(sender) = sender.take() else {
        return StatusCode::GONE.into_response();
    };
    if sender.send(result).is_err() {
        return StatusCode::GONE.into_response();
    }
    (
        [
            (header::CONTENT_TYPE, "text/plain; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
            (header::REFERRER_POLICY, "no-referrer"),
            (header::CONTENT_SECURITY_POLICY, "default-src 'none'"),
        ],
        "Sign-in response received. Return to OpenMIS to continue.",
    )
        .into_response()
}
