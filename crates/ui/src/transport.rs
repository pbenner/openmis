//! Explicit transport options; browser and native bridges use the same public
//! operations. No global endpoint, database connection or implicit retry exists.
use openmis_contracts::{
    Wire, dto,
    values::{Presence, StrongEtag},
};
use std::{
    collections::BTreeMap,
    future::Future,
    pin::Pin,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use url::Url;
pub mod files;
mod snapshots;
pub mod transfers;

#[derive(Clone)]
pub enum UiError {
    Configuration,
    CredentialStore,
    LoginCallbackConfiguration,
    Cancelled,
    LocalFile(String),
    Network,
    Timeout,
    Capacity,
    Busy,
    Protocol,
    SessionExpired,
    LogoutIncomplete,
    Incompatible,
    Problem(Box<dto::Problem>),
}
impl UiError {
    pub fn access_changed() -> Self {
        Self::Problem(Box::new(dto::Problem {
            r#type: "about:blank".into(), title: "Access changed".into(), status: 403.into(),
            detail: "Access changed. Cached record information has been cleared. Reload to check current access, and inspect Operations before repeating an unresolved change.".into(),
            code: "access_changed".into(), trace_id: "client-observation".into(), field_errors: vec![],
            operation_id: Default::default(), current_revision: Default::default(), retryable: Default::default(),
        }))
    }
    pub fn code(&self) -> &str {
        match self {
            Self::Configuration => "invalid_ui_configuration",
            Self::CredentialStore => "credential_store_unavailable",
            Self::LoginCallbackConfiguration => "login_callback_configuration",
            Self::Cancelled => "cancelled",
            Self::LocalFile(_) => "local_file_action_failed",
            Self::Network => "connection_unavailable",
            Self::Timeout => "request_timeout",
            Self::Capacity => "response_too_large",
            Self::Busy => "request_capacity_exceeded",
            Self::Protocol => "invalid_server_response",
            Self::SessionExpired => "session_expired",
            Self::LogoutIncomplete => "logout_incomplete",
            Self::Incompatible => "incompatible_api",
            Self::Problem(problem) => &problem.code,
        }
    }
    pub fn message(&self) -> &str {
        match self {
            Self::Configuration => "The application connection is not configured correctly.",
            Self::CredentialStore => "Unlock your operating system credential store and try again.",
            Self::LoginCallbackConfiguration => {
                "Set the browser sign-in return address supplied by your administrator in this workspace's settings, and check that its local port is available."
            }
            Self::Cancelled => "The local action was cancelled.",
            Self::LocalFile(message) => message,
            Self::Network => "The server could not be reached. Check the connection and try again.",
            Self::Timeout => {
                "The server did not respond in time. The operation may still be running."
            }
            Self::Capacity => {
                "This response is too large to display. Use a smaller page or contact your installation administrator."
            }
            Self::Busy => "Other requests are still running. Wait a moment, then try again.",
            Self::Protocol => "The server returned a response this client cannot read.",
            Self::SessionExpired => "Your session has ended. Sign in again to continue.",
            Self::LogoutIncomplete => {
                "Signed out locally. The server or credential store could not confirm revocation. Check your connection and unlock the credential store before signing in again."
            }
            Self::Incompatible => "This server needs a different version of the OpenMIS client.",
            Self::Problem(problem) => &problem.detail,
        }
    }
    pub fn unauthenticated(&self) -> bool {
        matches!(self, Self::SessionExpired | Self::LogoutIncomplete)
            || matches!(self,Self::Problem(problem) if problem.status.as_u64()==Some(401))
    }
}
impl std::fmt::Debug for UiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UiError")
            .field("code", &self.code())
            .finish()
    }
}
#[derive(Clone)]
pub struct Endpoint {
    base: Url,
}
impl Endpoint {
    pub fn new(base: &str, page: &str, allow_http_loopback: bool) -> Result<Self, UiError> {
        if base.is_empty() || base.len() > 2048 {
            return Err(UiError::Configuration);
        }
        let page = Url::parse(page).map_err(|_| UiError::Configuration)?;
        let mut base = page.join(base).map_err(|_| UiError::Configuration)?;
        let loopback = base.host_str().is_some_and(|host| {
            host == "localhost"
                || host
                    .parse::<std::net::IpAddr>()
                    .is_ok_and(|ip| ip.is_loopback())
        });
        if !(base.scheme() == "https"
            || (allow_http_loopback && base.scheme() == "http" && loopback))
            || base.host_str().is_none()
            || !base.username().is_empty()
            || base.password().is_some()
            || base.query().is_some()
            || base.fragment().is_some()
        {
            return Err(UiError::Configuration);
        }
        if !base.path().ends_with('/') {
            base.set_path(&format!("{}/", base.path()));
        }
        Ok(Self { base })
    }
    pub fn resource(&self, segments: &[&str], query: &[(&str, &str)]) -> Result<String, UiError> {
        let mut url = self.base.clone();
        {
            let mut path = url
                .path_segments_mut()
                .map_err(|_| UiError::Configuration)?;
            path.pop_if_empty();
            for segment in segments {
                if segment.is_empty()
                    || matches!(*segment, "." | "..")
                    || segment.contains('\0')
                    || segment.len() > 512
                {
                    return Err(UiError::Configuration);
                }
                path.push(segment);
            }
        }
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query.iter().copied());
        }
        Ok(url.into())
    }
}
pub struct HttpRequest {
    pub method: &'static str,
    pub url: String,
    pub headers: BTreeMap<String, String>,
    pub body: Option<String>,
    pub response_budget: ResponseBudget,
}
/// Portable client limits owned by the public operation, not by server input.
/// Catalog releases include the complete prepared artifact, including full BAM.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ResponseBudget {
    #[default]
    Ordinary,
    CatalogRelease,
    ModelApplications,
    SchemaProposal,
    SchemaReviewPackage,
    ProposalOperation,
    Transfer,
}
impl ResponseBudget {
    pub fn max_bytes(self) -> usize {
        match self {
            Self::Ordinary => 8 * 1024 * 1024,
            Self::CatalogRelease | Self::ModelApplications => 64 * 1024 * 1024,
            Self::SchemaProposal => 72 * 1024 * 1024,
            Self::SchemaReviewPackage => 192 * 1024 * 1024,
            Self::ProposalOperation => 76 * 1024 * 1024,
            Self::Transfer => 16 * 1024 * 1024,
        }
    }
    pub fn timeout_ms(self, ordinary: i32) -> i32 {
        match self {
            Self::Ordinary => ordinary,
            Self::Transfer => 60_000,
            Self::CatalogRelease | Self::ModelApplications => 60_000,
            Self::SchemaProposal | Self::SchemaReviewPackage | Self::ProposalOperation => 120_000,
        }
    }
}
pub struct HttpResponse {
    pub status: u16,
    pub headers: BTreeMap<String, String>,
    pub body: String,
}
pub struct HttpBytesRequest {
    pub method: &'static str,
    pub url: String,
    pub headers: BTreeMap<String, String>,
    pub body: Option<Vec<u8>>,
    pub success_status: u16,
}
pub struct HttpBytesResponse {
    pub status: u16,
    pub headers: BTreeMap<String, String>,
    pub body: Vec<u8>,
}
pub trait Transport: Send + Sync {
    fn send_bytes(
        &self,
        _request: HttpBytesRequest,
    ) -> Pin<Box<dyn Future<Output = Result<HttpBytesResponse, UiError>>>> {
        Box::pin(async { Err(UiError::Incompatible) })
    }

    fn send(
        &self,
        request: HttpRequest,
    ) -> Pin<Box<dyn Future<Output = Result<HttpResponse, UiError>>>>;
}
#[derive(Clone)]
pub struct Client {
    endpoint: Endpoint,
    transport: Arc<dyn Transport>,
    csrf: Arc<Mutex<Option<String>>>,
    proposal_operations: Arc<AtomicBool>,
    transfer_operations: Arc<AtomicBool>,
}
impl Client {
    pub fn new(endpoint: Endpoint, transport: Arc<dyn Transport>) -> Self {
        Self {
            endpoint,
            transport,
            csrf: Arc::new(Mutex::new(None)),
            proposal_operations: Arc::new(AtomicBool::new(false)),
            transfer_operations: Arc::new(AtomicBool::new(false)),
        }
    }
    pub fn forget_session(&self) {
        self.proposal_operations.store(false, Ordering::SeqCst);
        self.transfer_operations.store(false, Ordering::SeqCst);
        if let Ok(mut csrf) = self.csrf.lock() {
            *csrf = None;
        }
    }
    async fn request(
        &self,
        method: &'static str,
        segments: &[&str],
        query: &[(&str, &str)],
        body: Option<String>,
        mut headers: BTreeMap<String, String>,
    ) -> Result<HttpResponse, UiError> {
        if method != "GET" {
            if let Some(csrf) = self.csrf.lock().map_err(|_| UiError::Protocol)?.clone() {
                headers.insert("x-csrf-token".into(), csrf);
            }
            if body.is_some() {
                headers.insert("content-type".into(), "application/json".into());
            }
        }
        headers.insert("accept".into(), "application/json".into());
        let response_budget = match (method, segments) {
            ("GET", ["schema-catalog", _] | ["models", _, "bundle"]) => {
                ResponseBudget::CatalogRelease
            }
            ("GET", ["model-applications"]) => ResponseBudget::ModelApplications,
            ("GET", ["schema-proposals", _, "review-package"]) => {
                ResponseBudget::SchemaReviewPackage
            }
            ("GET", ["schema-proposals"] | ["schema-proposals", _]) => {
                ResponseBudget::SchemaProposal
            }
            ("POST" | "PATCH", ["schema-proposals", ..]) => ResponseBudget::ProposalOperation,
            (_, ["operations", ..]) if self.proposal_operations.load(Ordering::SeqCst) => {
                ResponseBudget::ProposalOperation
            }
            (_, ["transfers", ..]) => ResponseBudget::Transfer,
            (_, ["operations", ..]) if self.transfer_operations.load(Ordering::SeqCst) => {
                ResponseBudget::Transfer
            }
            _ => ResponseBudget::Ordinary,
        };
        let response = self
            .transport
            .send(HttpRequest {
                method,
                url: self.endpoint.resource(segments, query)?,
                headers,
                body,
                response_budget,
            })
            .await?;
        if response.body.len() > response_budget.max_bytes() {
            return Err(UiError::Capacity);
        }
        if !(200..300).contains(&response.status) {
            if response.status == 401 {
                self.forget_session();
            }
            let problem = dto::Problem::from_json(&response.body).map_err(|_| UiError::Protocol)?;
            if problem.status.as_u64() != Some(u64::from(response.status)) {
                return Err(UiError::Protocol);
            }
            return Err(UiError::Problem(Box::new(problem)));
        }
        if let Some(token) = response.headers.get("x-csrf-token") {
            if token.len() > 1024 || token.is_empty() {
                return Err(UiError::Protocol);
            }
            *self.csrf.lock().map_err(|_| UiError::Protocol)? = Some(token.clone());
        }
        Ok(response)
    }
    async fn get<T: Wire>(&self, segments: &[&str], query: &[(&str, &str)]) -> Result<T, UiError> {
        let response = self
            .request("GET", segments, query, None, BTreeMap::new())
            .await?;
        T::from_json(&response.body).map_err(|_| UiError::Protocol)
    }
    async fn post<T: Wire, B: Wire>(
        &self,
        segments: &[&str],
        body: &B,
        headers: BTreeMap<String, String>,
    ) -> Result<T, UiError> {
        let body = body.to_json().map_err(|_| UiError::Protocol)?;
        let response = self
            .request("POST", segments, &[], Some(body), headers)
            .await?;
        T::from_json(&response.body).map_err(|_| UiError::Protocol)
    }
    pub async fn list_auth_providers(&self) -> Result<dto::AuthProviderList, UiError> {
        self.get(&["auth", "providers"], &[]).await
    }
    pub async fn get_session(&self) -> Result<dto::Session, UiError> {
        self.get(&["auth", "session"], &[]).await
    }
    pub async fn get_capabilities(&self) -> Result<dto::Capabilities, UiError> {
        let capabilities: dto::Capabilities = self.get(&["capabilities"], &[]).await?;
        self.proposal_operations.store(
            capabilities
                .operations
                .iter()
                .any(|op| op == "get_schema_proposal"),
            Ordering::SeqCst,
        );
        self.transfer_operations.store(
            capabilities
                .operations
                .iter()
                .any(|op| op == "get_transfer"),
            Ordering::SeqCst,
        );
        Ok(capabilities)
    }
    pub async fn create_session(
        &self,
        request: &dto::CreateSessionRequest,
    ) -> Result<dto::SessionInitiation, UiError> {
        self.post(&["auth", "sessions"], request, BTreeMap::new())
            .await
    }
    pub async fn complete_session(
        &self,
        request: &dto::CompleteSessionRequest,
    ) -> Result<dto::Session, UiError> {
        self.post(&["auth", "sessions", "complete"], request, BTreeMap::new())
            .await
    }
    pub async fn refresh_session(&self) -> Result<dto::Session, UiError> {
        let response = self
            .request(
                "POST",
                &["auth", "session", "refresh"],
                &[],
                None,
                BTreeMap::new(),
            )
            .await?;
        dto::Session::from_json(&response.body).map_err(|_| UiError::Protocol)
    }
    pub async fn delete_session(&self) -> Result<(), UiError> {
        let response = self
            .request("DELETE", &["auth", "session"], &[], None, BTreeMap::new())
            .await?;
        if response.status != 204 {
            return Err(UiError::Protocol);
        }
        self.forget_session();
        Ok(())
    }
    pub async fn list_operations(
        &self,
        cursor: Option<&str>,
    ) -> Result<dto::OperationPage, UiError> {
        let mut query = vec![("limit", "25")];
        if let Some(cursor) = cursor {
            query.push(("cursor", cursor));
        }
        self.get(&["operations"], &query).await
    }
    pub async fn get_operation(&self, id: &str) -> Result<dto::Operation, UiError> {
        self.get(&["operations", id], &[]).await
    }
    pub async fn cancel_operation(
        &self,
        id: &str,
        key: &str,
        revision: &str,
        reason: Option<String>,
    ) -> Result<dto::Operation, UiError> {
        if !(16..=128).contains(&key.len()) {
            return Err(UiError::Protocol);
        }
        let etag = StrongEtag::from_revision(revision).map_err(|_| UiError::Protocol)?;
        self.post(
            &["operations", id, "cancel"],
            &dto::CancelOperationRequest {
                reason: reason.map(Presence::Present).unwrap_or(Presence::Missing),
            },
            BTreeMap::from([
                ("if-match".into(), etag.to_string()),
                ("idempotency-key".into(), key.into()),
            ]),
        )
        .await
    }
}

mod catalog;
mod management;
mod processes;

mod models;
mod proposals;
pub mod records;

mod search;

pub mod access;
