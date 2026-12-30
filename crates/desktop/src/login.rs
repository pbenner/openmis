//! Native browser sign-in keeps the callback and completion entirely in Rust.
pub mod callback;
use crate::{Error, bridge::BridgeRequest, credentials::SecretStore, transport::NativeClient};
use callback::{CallbackEndpoint, CallbackServer};
use openmis_contracts::{Wire, dto, values::Presence};
use std::{collections::BTreeMap, future::Future, time::Duration};

impl<S: SecretStore + 'static> NativeClient<S> {
    pub async fn sign_in<F, Fut>(
        &self,
        provider: String,
        open_browser: F,
    ) -> Result<dto::Session, Error>
    where
        F: FnOnce(String) -> Fut,
        Fut: Future<Output = Result<(), Error>>,
    {
        let _slot = self.login_lock.try_lock().map_err(|_| Error::Capacity)?;
        let (profile, generation) = self.begin_login()?;
        let endpoint = CallbackEndpoint::parse(
            profile
                .login_callback()
                .ok_or(Error::LoginCallbackConfiguration)?,
        )?;
        let listener = endpoint.bind().await?;
        let input = dto::CreateSessionRequest {
            provider_id: provider.clone(),
            mode: dto::CreateSessionRequestMode::BrowserRedirect,
            user_name: Presence::Missing,
            password: Presence::Missing,
            redirect_uri: Presence::Present(endpoint.url().into()),
            session_mode: dto::CreateSessionRequestSessionMode::Bearer,
        };
        let reply = self
            .request_native(
                post(
                    profile.api_base(),
                    "auth/sessions",
                    input.to_json().map_err(|_| Error::InvalidResponse)?,
                ),
                true,
            )
            .await?;
        if reply.status != 200 {
            return Err(Error::InvalidResponse);
        }
        let dto::SessionInitiation::Variant2(challenge) =
            dto::SessionInitiation::from_json(&reply.body).map_err(|_| Error::InvalidResponse)?
        else {
            return Err(Error::InvalidResponse);
        };
        if challenge.provider_id != provider
            || challenge.mode != dto::LoginChallengeMode::BrowserRedirect
        {
            return Err(Error::InvalidResponse);
        }
        let Presence::Present(target) = challenge.authorization_url else {
            return Err(Error::InvalidResponse);
        };
        let (target, state) = authorization_url(&target, profile.allow_loopback_http())?;
        if !self.login_current(generation) {
            return Err(Error::Cancelled);
        }
        let mut callback = CallbackServer::start(listener, endpoint, state);
        open_browser(target).await?;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(300);
        let response = loop {
            if !self.login_current(generation) || tokio::time::Instant::now() >= deadline {
                return Err(Error::Cancelled);
            }
            tokio::select! {response=&mut callback.response=>break response.map_err(|_|Error::Cancelled)??,_=tokio::time::sleep(Duration::from_millis(100))=>{}}
        };
        if !self.login_current(generation) {
            return Err(Error::Cancelled);
        }
        let input = dto::CompleteSessionRequest {
            challenge_id: challenge.challenge_id,
            provider_response: Presence::Present(response),
        };
        let reply = self
            .request_native(
                post(
                    profile.api_base(),
                    "auth/sessions/complete",
                    input.to_json().map_err(|_| Error::InvalidResponse)?,
                ),
                true,
            )
            .await?;
        if reply.status != 200 {
            return Err(Error::InvalidResponse);
        }
        if !self.login_current(generation) {
            self.request_native(
                BridgeRequest {
                    method: "DELETE".into(),
                    url: format!("{}auth/session", profile.api_base()),
                    headers: BTreeMap::new(),
                    body: None,
                },
                true,
            )
            .await?;
            return Err(Error::Cancelled);
        }
        dto::Session::from_json(&reply.body).map_err(|_| Error::InvalidResponse)
    }
}
fn post(base: &str, path: &str, body: String) -> BridgeRequest {
    BridgeRequest {
        method: "POST".into(),
        url: format!("{base}{path}"),
        headers: BTreeMap::from([
            ("content-type".into(), "application/json".into()),
            ("accept".into(), "application/json".into()),
        ]),
        body: Some(body),
    }
}
fn authorization_url(value: &str, allow_http: bool) -> Result<(String, String), Error> {
    let url = url::Url::parse(value).map_err(|_| Error::InvalidResponse)?;
    let loopback = matches!(url.host(),Some(url::Host::Ipv4(ip)) if ip.is_loopback())
        || matches!(url.host(),Some(url::Host::Ipv6(ip)) if ip.is_loopback());
    if value.len() > 16_384
        || !(url.scheme() == "https" || (allow_http && url.scheme() == "http" && loopback))
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return Err(Error::InvalidResponse);
    }
    let states: Vec<_> = url
        .query_pairs()
        .filter(|(key, _)| key == "state")
        .collect();
    if states.len() != 1 || states[0].1.is_empty() || states[0].1.len() > 512 {
        return Err(Error::InvalidResponse);
    }
    Ok((url.to_string(), states[0].1.to_string()))
}
