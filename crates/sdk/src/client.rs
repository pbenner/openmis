//! Pooled HTTP transport, bounded retries and session-scoped capability negotiation.
use crate::{ClientOptions, Error, Result};
use openmis_contracts::{Wire, dto, values::Presence};
use reqwest::{
    Method, Url,
    header::{AUTHORIZATION, CONTENT_TYPE, HeaderMap, HeaderValue},
};
use std::{
    collections::BTreeSet,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::Mutex;

pub(crate) struct Call {
    pub operation: &'static str,
    pub method: Method,
    pub path: String,
    pub query: Vec<(&'static str, String)>,
    pub headers: HeaderMap,
    pub body: Option<reqwest::Body>,
    pub statuses: &'static [u16],
}

pub(crate) struct Session {
    token: Option<HeaderValue>,
    operations: Option<BTreeSet<String>>,
}

pub(crate) fn response_type(headers: &HeaderMap, expected: &[&str]) -> bool {
    let mut values = headers.get_all(CONTENT_TYPE).iter();
    let Some(value) = values.next().and_then(|v| v.to_str().ok()) else {
        return false;
    };
    values.next().is_none()
        && expected
            .iter()
            .any(|media| openmis_contracts::matches_media_type(value, media))
}

#[test]
fn reject_missing_or_ambiguous_response_types() {
    let mut headers = HeaderMap::new();
    let expected = &["application/octet-stream"];
    assert!(!response_type(&headers, expected));
    headers.append(CONTENT_TYPE, HeaderValue::from_static(expected[0]));
    assert!(response_type(&headers, expected));
    headers.append(CONTENT_TYPE, HeaderValue::from_static("text/html"));
    assert!(!response_type(&headers, expected));
}

enum Reply {
    Text(String),
    Response(reqwest::Response),
}

impl Reply {
    fn text(self) -> String {
        match self {
            Self::Text(text) => text,
            Self::Response(_) => unreachable!("JSON collection was requested"),
        }
    }
    fn response(self) -> reqwest::Response {
        match self {
            Self::Response(response) => response,
            Self::Text(_) => unreachable!("Streaming response was requested"),
        }
    }
}

struct Inner {
    endpoint: Url,
    http: reqwest::Client,
    options: ClientOptions,
    session: Mutex<Session>,
    negotiation: Mutex<()>,
}

#[derive(Clone)]
pub struct Client {
    inner: Arc<Inner>,
}

impl Client {
    pub fn new(endpoint: &str, options: ClientOptions) -> Result<Self> {
        Self::build(endpoint, options, None)
    }

    /// Use an explicitly configured pooled transport. Its redirect, proxy and TLS
    /// policies belong to the caller; request and retry budgets still apply.
    pub fn with_transport(
        endpoint: &str,
        options: ClientOptions,
        transport: reqwest::Client,
    ) -> Result<Self> {
        Self::build(endpoint, options, Some(transport))
    }

    fn build(
        endpoint: &str,
        mut options: ClientOptions,
        transport: Option<reqwest::Client>,
    ) -> Result<Self> {
        let endpoint = Url::parse(endpoint).map_err(|_| Error::Configuration("endpoint"))?;
        let local = endpoint.host_str().is_some_and(|host| {
            host.trim_matches(['[', ']'])
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback())
        });
        if endpoint.cannot_be_a_base()
            || endpoint.host_str().is_none()
            || !endpoint.username().is_empty()
            || endpoint.password().is_some()
            || endpoint.query().is_some()
            || endpoint.fragment().is_some()
            || !endpoint.path().ends_with("/api/v1/")
            || !(endpoint.scheme() == "https"
                || (endpoint.scheme() == "http" && options.allow_loopback_http && local))
        {
            return Err(Error::Configuration("endpoint"));
        }
        if options.timeout.is_zero()
            || options.retry_budget.is_zero()
            || options.max_retries > 10
            || options.max_response_bytes == 0
            || options.max_response_bytes > 512 * 1024 * 1024
            || options.timeout > Duration::from_secs(86400)
            || options.retry_budget > Duration::from_secs(86400)
        {
            return Err(Error::Configuration("budgets"));
        }
        let token = options
            .bearer_token
            .take()
            .map(|value| bearer(&value))
            .transpose()?;
        let http = if let Some(transport) = transport {
            transport
        } else {
            reqwest::Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .connect_timeout(options.timeout)
                .timeout(options.timeout)
                .build()
                .map_err(|_| Error::Configuration("transport"))?
        };
        Ok(Self {
            inner: Arc::new(Inner {
                endpoint,
                http,
                options,
                session: Mutex::new(Session {
                    token,
                    operations: None,
                }),
                negotiation: Mutex::new(()),
            }),
        })
    }

    pub async fn negotiate(&self) -> Result<dto::Capabilities> {
        self.inner.session.lock().await.operations = None;
        let call = Call {
            operation: "get_capabilities",
            method: Method::GET,
            path: "capabilities".into(),
            query: vec![],
            headers: HeaderMap::new(),
            body: None,
            statuses: &[200],
        };
        let text = self.send(call, true).await?.text();
        let capabilities = decode::<dto::Capabilities>(&text)?;
        if capabilities.api_version != "1" {
            return Err(Error::UnsupportedVersion);
        }
        self.inner.session.lock().await.operations =
            Some(capabilities.operations.iter().cloned().collect());
        Ok(capabilities)
    }

    async fn ensure(&self, operation: &'static str) -> Result<()> {
        if matches!(
            operation,
            "get_health"
                | "get_capabilities"
                | "list_auth_providers"
                | "create_session"
                | "complete_session"
                | "get_session"
                | "delete_session"
                | "refresh_session"
        ) {
            return Ok(());
        }
        let _guard = self.inner.negotiation.lock().await;
        if self.inner.session.lock().await.operations.is_none() {
            self.negotiate().await?;
        }
        if !self
            .inner
            .session
            .lock()
            .await
            .operations
            .as_ref()
            .is_some_and(|ops| ops.contains(operation))
        {
            return Err(Error::UnsupportedOperation(operation));
        }
        Ok(())
    }

    pub(crate) async fn json<T: Wire>(&self, call: Call) -> Result<T> {
        self.ensure(call.operation).await?;
        let operation = call.operation;
        if operation == "get_capabilities" {
            self.inner.session.lock().await.operations = None;
        }
        let text = self.send(call, true).await?.text();
        let value = decode::<T>(&text)?;
        match operation {
            "get_capabilities" => {
                let cap = decode::<dto::Capabilities>(&text)?;
                if cap.api_version != "1" {
                    return Err(Error::UnsupportedVersion);
                }
                self.inner.session.lock().await.operations =
                    Some(cap.operations.into_iter().collect());
            }
            "create_session" | "complete_session" | "refresh_session" => {
                let session = if matches!(operation, "create_session" | "complete_session") {
                    match decode::<dto::SessionInitiation>(&text)? {
                        dto::SessionInitiation::Variant1(session) => Some(session),
                        dto::SessionInitiation::Variant2(_) => None,
                    }
                } else {
                    Some(decode::<dto::Session>(&text)?)
                };
                if let Some(session) = session {
                    let Presence::Present(token) = session.access_token else {
                        return Err(Error::Protocol {
                            schema: dto::Session::SCHEMA,
                            path: "/access_token".into(),
                        });
                    };
                    if session.mode != dto::SessionMode::Bearer || !session.identity.active {
                        return Err(Error::Protocol {
                            schema: dto::Session::SCHEMA,
                            path: "/mode".into(),
                        });
                    }
                    *self.inner.session.lock().await = Session {
                        token: Some(bearer(&token)?),
                        operations: None,
                    };
                    self.negotiate().await?;
                }
            }
            _ => {}
        }
        Ok(value)
    }

    pub(crate) async fn empty(&self, call: Call) -> Result<()> {
        self.ensure(call.operation).await?;
        let logout = call.operation == "delete_session";
        let result = self.send(call, false).await;
        if logout {
            *self.inner.session.lock().await = Session {
                token: None,
                operations: None,
            };
        }
        result?;
        Ok(())
    }

    pub(crate) async fn download(
        &self,
        call: Call,
        range: Option<crate::ByteRange>,
    ) -> Result<crate::DownloadStream> {
        self.ensure(call.operation).await?;
        let operation = call.operation;
        crate::DownloadStream::new(self.send(call, false).await?.response(), range, operation)
    }

    async fn send(&self, call: Call, collect: bool) -> Result<Reply> {
        let mut endpoint = self.inner.endpoint.clone();
        endpoint.set_path(&format!("{}{}", endpoint.path(), call.path));
        let mut request = self
            .inner
            .http
            .request(call.method.clone(), endpoint)
            .timeout(self.inner.options.timeout)
            .query(&call.query)
            .headers(call.headers);
        if let Some(token) = self.inner.session.lock().await.token.clone() {
            request = request.header(AUTHORIZATION, token);
        }
        if let Some(body) = call.body {
            request = request.body(body);
        }
        let request = request
            .build()
            .map_err(|_| Error::Configuration("request headers"))?;
        let replayable = call.method == Method::GET
            || request.headers().contains_key("idempotency-key")
            || call.operation == "put_transfer_chunk";
        let deadline = Instant::now() + self.inner.options.retry_budget;
        for attempt in 0..=self.inner.options.max_retries {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(Error::Timeout {
                    operation: call.operation,
                });
            }
            let copy = request.try_clone().ok_or(Error::InvalidChunk)?;
            let mut retry_after = Duration::ZERO;
            let result = tokio::time::timeout(remaining, async {
                let response = self.inner.http.execute(copy).await.map_err(|error| {
                    if error.is_timeout() {
                        Error::Timeout {
                            operation: call.operation,
                        }
                    } else {
                        Error::Transport {
                            operation: call.operation,
                        }
                    }
                })?;
                let status = response.status().as_u16();
                retry_after = response
                    .headers()
                    .get("retry-after")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.parse::<u64>().ok())
                    .map(Duration::from_secs)
                    .unwrap_or_default();
                if call.statuses.contains(&status) {
                    return if collect {
                        self.text(response, call.operation).await.map(Reply::Text)
                    } else {
                        Ok(Reply::Response(response))
                    };
                }
                if status < 400 {
                    return Err(Error::Protocol {
                        schema: "HTTP status",
                        path: String::new(),
                    });
                }
                let text = self.text(response, call.operation).await?;
                let problem = decode::<dto::Problem>(&text)?;
                if problem.status.as_u64() != Some(u64::from(status)) {
                    return Err(Error::Protocol {
                        schema: dto::Problem::SCHEMA,
                        path: "/status".into(),
                    });
                }
                if status == 401 {
                    self.inner.session.lock().await.operations = None;
                }
                Err(Error::Problem(Box::new(problem)))
            })
            .await
            .unwrap_or(Err(Error::Timeout {
                operation: call.operation,
            }));
            let error = match result {
                Ok(reply) => return Ok(reply),
                Err(error) => error,
            };
            let transient = match &error {
                Error::Timeout { .. } | Error::Transport { .. } => true,
                Error::Problem(problem) => {
                    matches!(problem.status.as_u64(), Some(429 | 502 | 503 | 504))
                        && matches!(problem.retryable, Presence::Present(true))
                }
                _ => false,
            };
            if !replayable || !transient || attempt == self.inner.options.max_retries {
                return Err(error);
            }
            let delay = self
                .inner
                .options
                .retry_delay
                .saturating_mul(1_u32 << attempt)
                .max(retry_after);
            if delay >= deadline.saturating_duration_since(Instant::now()) {
                return Err(Error::Timeout {
                    operation: call.operation,
                });
            }
            tokio::time::sleep(delay).await;
        }
        unreachable!("The bounded loop returns its final outcome")
    }

    async fn text(
        &self,
        mut response: reqwest::Response,
        operation: &'static str,
    ) -> Result<String> {
        if !response_type(
            response.headers(),
            &["application/json", "application/problem+json"],
        ) {
            return Err(Error::Protocol {
                schema: "Content-Type",
                path: String::new(),
            });
        }
        if response
            .content_length()
            .is_some_and(|n| n > self.inner.options.max_response_bytes as u64)
        {
            return Err(Error::ResponseTooLarge);
        }
        let mut data = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|error| {
            if error.is_timeout() {
                Error::Timeout { operation }
            } else {
                Error::Transport { operation }
            }
        })? {
            if data.len().saturating_add(chunk.len()) > self.inner.options.max_response_bytes {
                return Err(Error::ResponseTooLarge);
            }
            data.extend_from_slice(&chunk);
        }
        String::from_utf8(data).map_err(|_| Error::Protocol {
            schema: "UTF-8 JSON",
            path: String::new(),
        })
    }
}

fn bearer(token: &str) -> Result<HeaderValue> {
    if token.is_empty() || token.len() > 8192 {
        return Err(Error::Configuration("bearer_token"));
    }
    let mut value = HeaderValue::from_str(&format!("Bearer {token}"))
        .map_err(|_| Error::Configuration("bearer_token"))?;
    value.set_sensitive(true);
    Ok(value)
}

pub(crate) fn decode<T: Wire>(text: &str) -> Result<T> {
    if let Err(error) = serde_json::from_str::<T>(text)
        && error.to_string().starts_with("unknown variant")
    {
        return Err(Error::UnsupportedVariant { schema: T::SCHEMA });
    }
    T::from_json(text).map_err(|error| Error::Protocol {
        schema: T::SCHEMA,
        path: error.path,
    })
}

pub(crate) fn encode<T: Wire>(body: &T) -> Result<reqwest::Body> {
    body.to_json()
        .map(reqwest::Body::from)
        .map_err(|error| Error::Protocol {
            schema: T::SCHEMA,
            path: error.path,
        })
}

pub(crate) fn segment(value: &str) -> Result<String> {
    if value.is_empty() || matches!(value, "." | "..") {
        return Err(Error::Configuration("path parameter"));
    }
    Ok(
        percent_encoding::utf8_percent_encode(value, percent_encoding::NON_ALPHANUMERIC)
            .to_string(),
    )
}

pub(crate) fn mutation(headers: &mut HeaderMap, key: &str, etag: Option<&str>) -> Result<()> {
    if !(16..=128).contains(&key.len()) || key.bytes().any(|b| b.is_ascii_control()) {
        return Err(Error::Configuration("idempotency_key"));
    }
    headers.insert(
        "idempotency-key",
        HeaderValue::from_str(key).map_err(|_| Error::Configuration("idempotency_key"))?,
    );
    if let Some(etag) = etag {
        openmis_contracts::values::StrongEtag::parse(etag)
            .map_err(|_| Error::Configuration("if_match"))?;
        headers.insert(
            "if-match",
            HeaderValue::from_str(etag).map_err(|_| Error::Configuration("if_match"))?,
        );
    }
    Ok(())
}
