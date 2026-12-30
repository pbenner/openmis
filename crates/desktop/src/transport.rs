//! Profile-bound HTTP with no ambient cookies/proxies, redirects or automatic
//! mutation retry. All credential-store access runs outside the async executor.
mod exchange;
pub(crate) mod files;
mod response;
use crate::{
    Error,
    bridge::{BridgeRequest, Policy},
    credentials::{CredentialKey, SecretStore, Vault},
    profiles::Profile,
};
use openmis_contracts::{Wire, dto};
use serde::Serialize;
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::sync::Semaphore;

#[derive(Serialize)]
pub struct BridgeResponse {
    pub status: u16,
    pub headers: BTreeMap<String, String>,
    pub body: String,
}
struct Session<S: SecretStore> {
    policy: Policy,
    vault: Vault<S>,
    restored: bool,
    active: Arc<AtomicBool>,
}
pub struct NativeClient<S: SecretStore> {
    state: Arc<Mutex<Session<S>>>,
    client: reqwest::Client,
    slots: Arc<Semaphore>,
    active: Arc<AtomicBool>,
    login_generation: AtomicU64,
    pub(crate) login_lock: tokio::sync::Mutex<()>,
    pub(crate) selections: Arc<Mutex<crate::transfers::Selections>>,
    pub jobs: crate::transfers::jobs::Jobs,
}
impl<S: SecretStore + 'static> NativeClient<S> {
    pub fn new(profile: Profile, instance: &str, store: S) -> Result<Self, Error> {
        let key = CredentialKey::new(instance, &profile)?;
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(Duration::from_secs(60))
            .build()
            .map_err(|_| Error::Configuration)?;
        let active = Arc::new(AtomicBool::new(true));
        Ok(Self {
            state: Arc::new(Mutex::new(Session {
                policy: Policy::new(profile),
                vault: Vault::new(store, key),
                restored: false,
                active: active.clone(),
            })),
            client,
            slots: Arc::new(Semaphore::new(8)),
            active,
            login_generation: AtomicU64::new(0),
            login_lock: tokio::sync::Mutex::new(()),
            selections: Arc::new(Mutex::new(crate::transfers::Selections::new(10_000))),
            jobs: Default::default(),
        })
    }
    pub fn deactivate(&self) {
        self.active.store(false, Ordering::SeqCst);
        self.cancel_local_work();
    }
    pub fn cancel_local_work(&self) {
        self.jobs.cancel_all();
        if let Ok(mut selections) = self.selections.lock() {
            selections.clear();
        }
    }
    pub fn is_active(&self) -> bool {
        self.active.load(Ordering::SeqCst)
    }
    pub(crate) fn resource(
        &self,
        segments: &[&str],
        query: &[(&str, &str)],
    ) -> Result<String, Error> {
        let state = self.state.lock().map_err(|_| Error::Configuration)?;
        if !self.is_active() {
            return Err(Error::SessionExpired);
        }
        let mut url =
            url::Url::parse(state.policy.profile().api_base()).map_err(|_| Error::Configuration)?;
        {
            let mut path = url.path_segments_mut().map_err(|_| Error::Configuration)?;
            path.pop_if_empty();
            for segment in segments {
                if segment.is_empty()
                    || segment.len() > 512
                    || matches!(*segment, "." | "..")
                    || segment.chars().any(char::is_control)
                {
                    return Err(Error::Forbidden);
                }
                path.push(segment);
            }
        }
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query.iter().copied());
        }
        Ok(url.into())
    }
    pub async fn request(&self, request: BridgeRequest) -> Result<BridgeResponse, Error> {
        self.request_native(request, false).await
    }
    pub(crate) fn begin_login(&self) -> Result<(Profile, u64), Error> {
        let state = self.state.lock().map_err(|_| Error::Configuration)?;
        if !self.active.load(Ordering::SeqCst) {
            return Err(Error::SessionExpired);
        }
        let generation = self.login_generation.fetch_add(1, Ordering::SeqCst) + 1;
        Ok((state.policy.profile().clone(), generation))
    }
    pub fn cancel_sign_in(&self) {
        self.login_generation.fetch_add(1, Ordering::SeqCst);
    }
    pub(crate) fn login_current(&self, generation: u64) -> bool {
        self.active.load(Ordering::SeqCst)
            && self.login_generation.load(Ordering::SeqCst) == generation
    }
    pub(crate) async fn request_native(
        &self,
        mut request: BridgeRequest,
        native_login: bool,
    ) -> Result<BridgeResponse, Error> {
        let _slot = self.slots.try_acquire().map_err(|_| Error::Capacity)?;
        let (target, operation, budget) = {
            let state = self.state.lock().map_err(|_| Error::Configuration)?;
            if !state.active.load(Ordering::SeqCst) {
                return Err(Error::SessionExpired);
            }
            let target = state.policy.authorize(&request)?;
            let operation = state.policy.operation(&request.method, &target)?;
            if matches!(
                operation,
                "download_dataset_file"
                    | "download_entity_file"
                    | "download_snapshot_file"
                    | "put_transfer_chunk"
            ) {
                return Err(Error::Forbidden);
            }
            if !response::bootstrap_operation(operation) {
                state.policy.require_operation(operation)?;
            }
            let budget = response::budget(
                operation,
                state
                    .policy
                    .require_operation("get_schema_proposal")
                    .is_ok(),
                state.policy.require_operation("get_transfer").is_ok(),
            );
            (target, operation, budget)
        };
        let _login_guard = if !native_login
            && matches!(
                operation,
                "create_session" | "complete_session" | "refresh_session"
            ) {
            Some(self.login_lock.try_lock().map_err(|_| Error::Capacity)?)
        } else {
            None
        };
        if operation == "complete_session" && !native_login {
            return Err(Error::Forbidden);
        }
        if operation == "delete_session" {
            self.cancel_sign_in();
            self.cancel_local_work();
        }
        if operation == "create_session" {
            let text = request.body.take().ok_or(Error::InvalidResponse)?;
            if text.len() > 32_768 {
                return Err(Error::Capacity);
            }
            let mut input =
                dto::CreateSessionRequest::from_json(&text).map_err(|_| Error::InvalidResponse)?;
            input.session_mode = dto::CreateSessionRequestSessionMode::Bearer;
            // External browser redirects need the explicitly configured native
            // callback; they are introduced with the native sign-in command.
            if input.mode != dto::CreateSessionRequestMode::Credentials && !native_login {
                return Err(Error::Incompatible);
            }
            request.body = Some(input.to_json().map_err(|_| Error::InvalidResponse)?);
        }
        let state = self.state.clone();
        let (token, generation, cleanup_failed) = tokio::task::spawn_blocking(move || {
            let mut state = state.lock().map_err(|_| Error::Configuration)?;
            if !state.active.load(Ordering::SeqCst) {
                return Err(Error::SessionExpired);
            }
            if !state.restored && !response::public_operation(operation) {
                state.vault.restore()?;
                state.restored = true;
            }
            let token = if response::public_operation(operation) {
                None
            } else {
                state.vault.authorization()?
            };
            let cleanup_failed = if operation == "delete_session" {
                state.policy.invalidate();
                state.restored = true;
                state.vault.clear().is_err()
            } else {
                false
            };
            Ok((token, state.vault.generation(), cleanup_failed))
        })
        .await
        .map_err(|_| Error::Configuration)??;
        if !self.active.load(Ordering::SeqCst) {
            return Err(Error::SessionExpired);
        }
        let method =
            reqwest::Method::from_bytes(request.method.as_bytes()).map_err(|_| Error::Forbidden)?;
        let mut outgoing = self
            .client
            .request(method, target)
            .timeout(Duration::from_millis(budget.timeout_ms(15_000) as u64));
        for (name, value) in request.headers {
            outgoing = outgoing.header(name, value);
        }
        if let Some(token) = token {
            let mut value = reqwest::header::HeaderValue::from_str(&token)
                .map_err(|_| Error::CredentialStore)?;
            value.set_sensitive(true);
            outgoing = outgoing.header(reqwest::header::AUTHORIZATION, value);
        }
        if let Some(body) = request.body {
            outgoing = outgoing.body(body);
        }
        let reply = exchange::send(outgoing, budget).await.map_err(|error| {
            if operation == "delete_session" {
                Error::LogoutIncomplete
            } else {
                error
            }
        })?;
        if operation == "delete_session" && (cleanup_failed || !matches!(reply.status, 204 | 401)) {
            return Err(Error::LogoutIncomplete);
        }
        let state = self.state.clone();
        tokio::task::spawn_blocking(move || {
            response::observe(&state, operation, generation, reply, native_login)
        })
        .await
        .map_err(|_| Error::Configuration)?
    }
}
