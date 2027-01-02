//! Authentication transport. Secrets are confined to bounded request bodies, secure
//! cookies and one-time issuance responses; none enter tracing or business receipts.
use super::{ServiceState, TraceId, problem, wire};
use crate::auth::Directory as AccessDirectory;
use crate::auth::{
    providers::ProviderError,
    sessions::{self, Authenticated, CsrfContext, SessionError, SessionMode},
    settings::{Provider, ProviderRegistry},
};
use axum::{
    body::to_bytes,
    extract::{Request, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use openmis_compatibility::openbis_7_0::access::NativeIdentity;
use openmis_contracts::{
    Wire, dto,
    values::{Nullable, Presence},
};
use openmis_coordination::{
    control::ControlStore,
    sessions::{ChallengeIssue, SessionIssue, SessionStoreError},
};
use std::sync::Arc;

const SESSION_COOKIE: &str = "__Host-openmis";
const LOGIN_COOKIE: &str = "__Host-openmis-login";
const CSRF_HEADER: &str = "x-csrf-token";
const LOGIN_TTL: u32 = 300;
const AUTH_BODY_LIMIT: usize = 32_768;

pub(super) enum Failure {
    Unauthorized,
    Forbidden,
    BadRequest,
    Unavailable,
    Capacity,
}
impl From<SessionError> for Failure {
    fn from(error: SessionError) -> Self {
        match error {
            SessionError::Unauthenticated => Self::Unauthorized,
            SessionError::CsrfRejected => Self::Forbidden,
            SessionError::Unavailable => Self::Unavailable,
        }
    }
}
impl From<ProviderError> for Failure {
    fn from(error: ProviderError) -> Self {
        match error {
            ProviderError::Rejected => Self::Unauthorized,
            ProviderError::UnsupportedMode => Self::BadRequest,
            _ => Self::Unavailable,
        }
    }
}
impl From<SessionStoreError> for Failure {
    fn from(error: SessionStoreError) -> Self {
        match error {
            SessionStoreError::Capacity => Self::Capacity,
            _ => Self::Unavailable,
        }
    }
}
impl Failure {
    pub(super) fn response(self, trace: &TraceId) -> Response {
        let (status, code, detail, retryable) = match self {
            Self::Unauthorized => (
                StatusCode::UNAUTHORIZED,
                "authentication_required",
                "A valid session or login is required.",
                false,
            ),
            Self::Forbidden => (
                StatusCode::FORBIDDEN,
                "csrf_rejected",
                "The browser request could not be verified.",
                false,
            ),
            Self::BadRequest => (
                StatusCode::BAD_REQUEST,
                "invalid_authentication_request",
                "The authentication request or mode is not supported.",
                false,
            ),
            Self::Unavailable => (
                StatusCode::SERVICE_UNAVAILABLE,
                "authentication_unavailable",
                "Authentication services are unavailable.",
                true,
            ),
            Self::Capacity => (
                StatusCode::TOO_MANY_REQUESTS,
                "authentication_capacity_exceeded",
                "Authentication capacity is exhausted.",
                true,
            ),
        };
        no_store(problem(status, code, detail, trace, retryable))
    }
}
fn no_store(mut response: Response) -> Response {
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
        .headers_mut()
        .insert(header::PRAGMA, HeaderValue::from_static("no-cache"));
    response
}
fn services(
    state: &ServiceState,
) -> Result<(&ControlStore, &ProviderRegistry, &AccessDirectory), Failure> {
    Ok((
        state.control.as_ref().ok_or(Failure::Unavailable)?,
        state
            .authentication
            .as_deref()
            .ok_or(Failure::Unavailable)?,
        state.identities.as_ref().ok_or(Failure::Unavailable)?,
    ))
}
fn single<'a>(headers: &'a HeaderMap, name: &str) -> Result<Option<&'a str>, Failure> {
    let mut values = headers.get_all(name).iter();
    let first = values
        .next()
        .map(|value| value.to_str().map_err(|_| Failure::Unauthorized))
        .transpose()?;
    if values.next().is_some() {
        return Err(Failure::Unauthorized);
    }
    Ok(first)
}
fn cookie(headers: &HeaderMap, name: &str) -> Result<Option<String>, Failure> {
    let mut result = None;
    for header in headers.get_all(header::COOKIE) {
        for item in header
            .to_str()
            .map_err(|_| Failure::Unauthorized)?
            .split(';')
        {
            if let Some((key, value)) = item.trim().split_once('=')
                && key == name
            {
                if result.is_some() || value.is_empty() || value.len() > 512 {
                    return Err(Failure::Unauthorized);
                }
                result = Some(value.to_owned());
            }
        }
    }
    Ok(result)
}
fn origin(headers: &HeaderMap, registry: &ProviderRegistry) -> Result<(), Failure> {
    if single(headers, "origin")? != Some(registry.config.origin.as_str()) {
        return Err(Failure::Forbidden);
    }
    Ok(())
}
fn set_cookie(response: &mut Response, name: &str, value: &str, ttl: i64) -> Result<(), Failure> {
    let value = HeaderValue::from_str(&format!(
        "{name}={value}; Path=/; Max-Age={}; Secure; HttpOnly; SameSite=Lax",
        ttl.max(0)
    ))
    .map_err(|_| Failure::Unavailable)?;
    response.headers_mut().append(header::SET_COOKIE, value);
    Ok(())
}
async fn body<T: Wire>(request: Request) -> Result<T, Failure> {
    let media = single(request.headers(), "content-type")?
        .ok_or(Failure::BadRequest)?
        .split(';')
        .next()
        .unwrap_or("")
        .trim();
    if !media.eq_ignore_ascii_case("application/json") {
        return Err(Failure::BadRequest);
    }
    let bytes = to_bytes(request.into_body(), AUTH_BODY_LIMIT)
        .await
        .map_err(|_| Failure::BadRequest)?;
    T::from_json(std::str::from_utf8(&bytes).map_err(|_| Failure::BadRequest)?)
        .map_err(|_| Failure::BadRequest)
}
fn required<T>(value: Presence<T>) -> Result<T, Failure> {
    match value {
        Presence::Present(value) => Ok(value),
        Presence::Missing => Err(Failure::BadRequest),
    }
}
fn absent<T>(value: &Presence<T>) -> bool {
    matches!(value, Presence::Missing)
}

pub(super) async fn authenticate(
    state: &ServiceState,
    headers: &HeaderMap,
    mutation: bool,
) -> Result<Authenticated, Failure> {
    let browser = cookie(headers, SESSION_COOKIE)?;
    let authorization = single(headers, "authorization")?;
    let (token, mode) = match (authorization, browser) {
        (Some(value), None) => {
            let (scheme, token) = value.split_once(' ').ok_or(Failure::Unauthorized)?;
            if !scheme.eq_ignore_ascii_case("bearer") {
                return Err(Failure::Unauthorized);
            }
            (token.to_owned(), SessionMode::Bearer)
        }
        (None, Some(token)) => (token, SessionMode::Cookie),
        _ => return Err(Failure::Unauthorized),
    };
    let (store, registry, directory) = services(state)?;
    let verified = sessions::verify(store, registry, directory, &token, mode).await?;
    sessions::validate_csrf(&CsrfContext {
        mode,
        mutation,
        expected_origin: &registry.config.origin,
        origin: single(headers, "origin")?,
        expected_token: &verified.session.csrf_secret,
        supplied_token: single(headers, CSRF_HEADER)?,
    })?;
    Ok(verified)
}

fn session_response(
    session: &openmis_coordination::sessions::StoredSession,
    native: &NativeIdentity,
    new_token: Option<&str>,
) -> Result<Response, Failure> {
    let mode = sessions::mode(&session.mode)?;
    let identity = dto::Identity {
        id: dto::Id(native.identity.id.clone()),
        revision: dto::Revision(native.revision.clone()),
        user_name: native.identity.user_name.clone(),
        display_name: native.display_name.clone(),
        provider_id: Presence::Present(session.provider_id.clone()),
        provider_subject: Presence::Missing,
        active: native.identity.active,
        email: Presence::Present(match &native.email {
            Some(value) => Nullable::Value(value.clone()),
            None => Nullable::Null,
        }),
    };
    let value = dto::Session {
        id: dto::Id(session.id.clone()),
        identity,
        expires_at: sessions::timestamp(session.expires_at)?,
        mode: match mode {
            SessionMode::Cookie => dto::SessionMode::Cookie,
            SessionMode::Bearer => dto::SessionMode::Bearer,
        },
        access_token: match (mode, new_token) {
            (SessionMode::Bearer, Some(token)) => Presence::Present(token.into()),
            _ => Presence::Missing,
        },
    };
    let encoded = value.to_json().map_err(|_| Failure::Unavailable)?;
    let mut response =
        no_store(([(header::CONTENT_TYPE, "application/json")], encoded).into_response());
    if mode == SessionMode::Cookie {
        response.headers_mut().insert(
            CSRF_HEADER,
            HeaderValue::from_str(&session.csrf_secret).map_err(|_| Failure::Unavailable)?,
        );
        if let Some(token) = new_token {
            set_cookie(
                &mut response,
                SESSION_COOKIE,
                token,
                session.expires_at - session.server_now,
            )?;
        }
    }
    Ok(response)
}
async fn issue(
    state: &ServiceState,
    provider_id: String,
    subject: String,
    native: NativeIdentity,
    mode: SessionMode,
) -> Result<Response, Failure> {
    let (store, registry, _) = services(state)?;
    let token = sessions::random_secret();
    let stored = store
        .issue_session(
            SessionIssue {
                id: sessions::random_secret(),
                identity_id: native.identity.id.clone(),
                provider_id,
                provider_subject: subject,
                mode: mode.as_str().into(),
                token_digest: sessions::token_digest(&token),
                csrf_secret: sessions::random_secret(),
                ttl_seconds: registry.config.session_ttl_seconds as u32,
                identity_expires_at: native.identity.expires_at,
            },
            registry.config.limits,
        )
        .await?;
    session_response(&stored, &native, Some(&token))
}

pub async fn providers(State(state): State<Arc<ServiceState>>) -> Response {
    let items = state
        .authentication
        .as_ref()
        .map(|registry| {
            registry
                .config
                .providers
                .iter()
                .filter_map(|definition| {
                    let mode = match registry.providers.get(&definition.id)? {
                        Provider::Oidc(_) => dto::AuthProviderModesItem::BrowserRedirect,
                        Provider::Ldap(_) => dto::AuthProviderModesItem::Credentials,
                    };
                    Some(dto::AuthProvider {
                        id: dto::Id(definition.id.clone()),
                        label: definition.label.clone(),
                        modes: vec![mode],
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    no_store(wire(&dto::AuthProviderList { items }))
}
pub async fn create(State(state): State<Arc<ServiceState>>, request: Request) -> Response {
    let trace = request
        .extensions()
        .get::<TraceId>()
        .expect("admission trace")
        .clone();
    match create_inner(&state, request).await {
        Ok(response) => response,
        Err(error) => error.response(&trace),
    }
}
async fn create_inner(state: &ServiceState, request: Request) -> Result<Response, Failure> {
    let (store, registry, directory) = services(state)?;
    let headers = request.headers().clone();
    let input: dto::CreateSessionRequest = body(request).await?;
    let mode = match input.session_mode {
        dto::CreateSessionRequestSessionMode::Cookie => SessionMode::Cookie,
        dto::CreateSessionRequestSessionMode::Bearer => SessionMode::Bearer,
    };
    if mode == SessionMode::Cookie {
        origin(&headers, registry)?;
    }
    match (&input.mode, registry.providers.get(&input.provider_id)) {
        (dto::CreateSessionRequestMode::Credentials, Some(Provider::Ldap(_))) => {
            if !absent(&input.redirect_uri) {
                return Err(Failure::BadRequest);
            }
            let username = required(input.user_name)?;
            let password = required(input.password)?;
            let now = store.authentication_time().await?;
            let native = registry
                .credentials(directory, &input.provider_id, &username, &password, now)
                .await?;
            let subject = registry
                .config
                .bindings
                .iter()
                .find(|binding| {
                    binding.provider_id == input.provider_id && binding.native_user_name == username
                })
                .ok_or(Failure::Unauthorized)?
                .subject
                .clone();
            issue(state, input.provider_id, subject, native, mode).await
        }
        (dto::CreateSessionRequestMode::BrowserRedirect, Some(Provider::Oidc(provider))) => {
            if !absent(&input.user_name) || !absent(&input.password) {
                return Err(Failure::BadRequest);
            }
            let redirect = required(input.redirect_uri)?;
            let (url, transient) = provider.begin(&redirect)?;
            let id = sessions::random_secret();
            let binding = if mode == SessionMode::Cookie {
                Some(sessions::random_secret())
            } else {
                None
            };
            let now = store.authentication_time().await?;
            store
                .issue_challenge(
                    ChallengeIssue {
                        id: id.clone(),
                        provider_id: input.provider_id.clone(),
                        mode: mode.as_str().into(),
                        transient: serde_json::to_value(transient)
                            .map_err(|_| Failure::Unavailable)?,
                        browser_binding_digest: binding.as_deref().map(sessions::token_digest),
                        ttl_seconds: LOGIN_TTL,
                    },
                    registry.config.limits,
                )
                .await?;
            let mut response = no_store(wire(&dto::LoginChallenge {
                challenge_id: dto::Id(id),
                provider_id: input.provider_id,
                mode: dto::LoginChallengeMode::BrowserRedirect,
                authorization_url: Presence::Present(url),
                user_code: Presence::Missing,
                verification_uri: Presence::Missing,
                expires_at: sessions::timestamp(now + i64::from(LOGIN_TTL))?,
                poll_after_seconds: Presence::Missing,
            }));
            if let Some(binding) = binding {
                set_cookie(&mut response, LOGIN_COOKIE, &binding, i64::from(LOGIN_TTL))?;
            }
            Ok(response)
        }
        _ => Err(Failure::BadRequest),
    }
}
pub async fn complete(State(state): State<Arc<ServiceState>>, request: Request) -> Response {
    let trace = request
        .extensions()
        .get::<TraceId>()
        .expect("admission trace")
        .clone();
    match complete_inner(&state, request).await {
        Ok(response) => response,
        Err(error) => error.response(&trace),
    }
}
async fn complete_inner(state: &ServiceState, request: Request) -> Result<Response, Failure> {
    let (store, registry, directory) = services(state)?;
    let headers = request.headers().clone();
    let input: dto::CompleteSessionRequest = body(request).await?;
    let response = required(input.provider_response)?;
    if response.len() != 2 {
        return Err(Failure::BadRequest);
    }
    let state_response = response.get("state").ok_or(Failure::BadRequest)?.clone();
    let code = response.get("code").ok_or(Failure::BadRequest)?.clone();
    let binding = cookie(&headers, LOGIN_COOKIE)?;
    if binding.is_some() {
        origin(&headers, registry)?;
    }
    let digest = binding.as_deref().map(sessions::token_digest);
    let challenge = store
        .claim_challenge(&input.challenge_id.0, digest.as_deref())
        .await?
        .ok_or(Failure::Unauthorized)?;
    let mode = sessions::mode(&challenge.mode)?;
    if mode == SessionMode::Cookie {
        origin(&headers, registry)?;
    }
    let Some(Provider::Oidc(provider)) = registry.providers.get(&challenge.provider_id) else {
        return Err(Failure::Unauthorized);
    };
    let transient =
        serde_json::from_value(challenge.transient).map_err(|_| Failure::Unavailable)?;
    let subject = provider.complete(transient, &state_response, code).await?;
    let now = store.authentication_time().await?;
    let native = registry
        .resolve_subject(directory, &challenge.provider_id, &subject, now)
        .await?;
    let mut result = issue(state, challenge.provider_id, subject, native, mode).await?;
    if mode == SessionMode::Cookie {
        set_cookie(&mut result, LOGIN_COOKIE, "", 0)?;
    }
    Ok(result)
}
pub async fn inspect(State(state): State<Arc<ServiceState>>, request: Request) -> Response {
    let trace = request
        .extensions()
        .get::<TraceId>()
        .expect("admission trace")
        .clone();
    let headers = request.headers().clone();
    drop(request);
    let result = async {
        let verified = authenticate(&state, &headers, false).await?;
        session_response(&verified.session, &verified.identity, None)
    }
    .await;
    match result {
        Ok(response) => response,
        Err(error) => error.response(&trace),
    }
}
pub async fn delete(State(state): State<Arc<ServiceState>>, request: Request) -> Response {
    let trace = request
        .extensions()
        .get::<TraceId>()
        .expect("admission trace")
        .clone();
    let headers = request.headers().clone();
    drop(request);
    let result: Result<_, Failure> = async {
        let verified = authenticate(&state, &headers, true).await?;
        services(&state)?
            .0
            .revoke_session(&verified.session.id)
            .await?;
        let mut response = no_store(StatusCode::NO_CONTENT.into_response());
        if verified.session.mode == "cookie" {
            set_cookie(&mut response, SESSION_COOKIE, "", 0)?;
        }
        Ok(response)
    }
    .await;
    match result {
        Ok(response) => response,
        Err(error) => error.response(&trace),
    }
}
pub async fn refresh(State(state): State<Arc<ServiceState>>, request: Request) -> Response {
    let trace = request
        .extensions()
        .get::<TraceId>()
        .expect("admission trace")
        .clone();
    let headers = request.headers().clone();
    drop(request);
    let result: Result<_, Failure> = async {
        let verified = authenticate(&state, &headers, true).await?;
        let token = sessions::random_secret();
        let csrf = sessions::random_secret();
        let stored = services(&state)?
            .0
            .rotate_session(
                &verified.session.id,
                &verified.token_digest,
                &sessions::token_digest(&token),
                &csrf,
            )
            .await?
            .ok_or(Failure::Unauthorized)?;
        session_response(&stored, &verified.identity, Some(&token))
    }
    .await;
    match result {
        Ok(response) => response,
        Err(error) => error.response(&trace),
    }
}
