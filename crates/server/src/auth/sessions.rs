//! Session boundary policies and verification against shared state. Session identity
//! never freezes native permissions or a removed provider-to-identity binding.
use openmis_domain::authorization::Identity;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionMode {
    Cookie,
    Bearer,
}
#[derive(Debug, Clone)]
pub struct SessionRecord {
    pub id: String,
    pub identity_id: String,
    pub provider_id: String,
    pub expires_at: i64,
    pub revoked_at: Option<i64>,
    pub mode: SessionMode,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionError {
    Unauthenticated,
    CsrfRejected,
    Unavailable,
}
impl SessionRecord {
    pub fn validate(&self, current_identity: &Identity, now: i64) -> Result<(), SessionError> {
        if self.id.is_empty()
            || self.provider_id.is_empty()
            || self.identity_id != current_identity.id
            || self.expires_at <= now
            || self.revoked_at.is_some()
            || !current_identity.valid_at(now)
        {
            Err(SessionError::Unauthenticated)
        } else {
            Ok(())
        }
    }
}
// No Debug: CSRF tokens are secret values, and raw request headers are not logged.
pub struct CsrfContext<'a> {
    pub mode: SessionMode,
    pub mutation: bool,
    pub expected_origin: &'a str,
    pub origin: Option<&'a str>,
    pub expected_token: &'a str,
    pub supplied_token: Option<&'a str>,
}
pub fn validate_csrf(context: &CsrfContext<'_>) -> Result<(), SessionError> {
    if context.mode == SessionMode::Bearer || !context.mutation {
        return Ok(());
    }
    let token = context.supplied_token.ok_or(SessionError::CsrfRejected)?;
    if context.origin != Some(context.expected_origin)
        || context.expected_origin.is_empty()
        || context.expected_token.is_empty()
        || token.is_empty()
        || token.len() > 4096
    {
        return Err(SessionError::CsrfRejected);
    }
    // The enabled timing-resistant-secret-traits feature provides the library's
    // secret comparison. No hand-written cryptographic primitive is used here.
    if openidconnect::CsrfToken::new(token.into())
        == openidconnect::CsrfToken::new(context.expected_token.into())
    {
        Ok(())
    } else {
        Err(SessionError::CsrfRejected)
    }
}

pub fn random_secret() -> String {
    openidconnect::CsrfToken::new_random_len(32)
        .secret()
        .clone()
}
pub fn token_digest(token: &str) -> Vec<u8> {
    use sha2::{Digest, Sha256};
    Sha256::digest(token.as_bytes()).to_vec()
}
pub fn timestamp(seconds: i64) -> Result<openmis_contracts::dto::Timestamp, SessionError> {
    chrono::DateTime::from_timestamp(seconds, 0)
        .map(|time| {
            openmis_contracts::dto::Timestamp(
                time.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            )
        })
        .ok_or(SessionError::Unavailable)
}
pub fn mode(value: &str) -> Result<SessionMode, SessionError> {
    match value {
        "cookie" => Ok(SessionMode::Cookie),
        "bearer" => Ok(SessionMode::Bearer),
        _ => Err(SessionError::Unauthenticated),
    }
}
impl SessionMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Cookie => "cookie",
            Self::Bearer => "bearer",
        }
    }
}

/// No Debug implementation: this context carries a private CSRF secret. Current
/// access is attached for downstream policies, never accepted from client claims.
pub struct Authenticated {
    pub session: openmis_coordination::sessions::StoredSession,
    pub identity: openmis_compatibility::openbis_7_0::access::NativeIdentity,
    pub access: openmis_domain::authorization::AccessContext,
    pub token_digest: Vec<u8>,
}
pub async fn verify(
    store: &openmis_coordination::control::ControlStore,
    registry: &super::settings::ProviderRegistry,
    directory: &openmis_compatibility::openbis_7_0::access::AccessDirectory,
    token: &str,
    supplied_mode: SessionMode,
) -> Result<Authenticated, SessionError> {
    if token.len() != 43
        || !token
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
    {
        return Err(SessionError::Unauthenticated);
    }
    verify_digest(
        store,
        registry,
        directory,
        token_digest(token),
        supplied_mode,
    )
    .await
}
/// Repeat the existing session/provider/native checks after bounded asynchronous work.
pub async fn recheck(
    store: &openmis_coordination::control::ControlStore,
    registry: &super::settings::ProviderRegistry,
    directory: &openmis_compatibility::openbis_7_0::access::AccessDirectory,
    authenticated: &Authenticated,
) -> Result<Authenticated, SessionError> {
    verify_digest(
        store,
        registry,
        directory,
        authenticated.token_digest.clone(),
        mode(&authenticated.session.mode)?,
    )
    .await
}
async fn verify_digest(
    store: &openmis_coordination::control::ControlStore,
    registry: &super::settings::ProviderRegistry,
    directory: &openmis_compatibility::openbis_7_0::access::AccessDirectory,
    token_digest: Vec<u8>,
    supplied_mode: SessionMode,
) -> Result<Authenticated, SessionError> {
    let session = store
        .lookup_session(&token_digest)
        .await
        .map_err(|_| SessionError::Unavailable)?
        .ok_or(SessionError::Unauthenticated)?;
    if mode(&session.mode)? != supplied_mode {
        return Err(SessionError::Unauthenticated);
    }
    let identity = registry
        .resolve_subject(
            directory,
            &session.provider_id,
            &session.provider_subject,
            session.server_now,
        )
        .await
        .map_err(|error| match error {
            super::providers::ProviderError::Unavailable => SessionError::Unavailable,
            _ => SessionError::Unauthenticated,
        })?;
    SessionRecord {
        id: session.id.clone(),
        identity_id: session.identity_id.clone(),
        provider_id: session.provider_id.clone(),
        expires_at: session.expires_at,
        revoked_at: session.revoked_at,
        mode: supplied_mode,
    }
    .validate(&identity.identity, session.server_now)?;
    let access = directory
        .current(&identity.identity.id)
        .await
        .map_err(|_| SessionError::Unavailable)?
        .ok_or(SessionError::Unauthenticated)?;
    if !access.identity.valid_at(session.server_now) {
        return Err(SessionError::Unauthenticated);
    }
    Ok(Authenticated {
        session,
        identity,
        access,
        token_digest,
    })
}
