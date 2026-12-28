//! Durable authentication state in the control database only. Session bearer values
//! are represented solely by digests. Transient challenge secrets never enter business
//! operation receipts, and consumed challenge contents are erased atomically.
use crate::control::ControlStore;
use serde_json::Value;
use sqlx::{PgConnection, Row, postgres::PgRow};
use std::fmt;

#[derive(Debug, Clone, Copy)]
pub struct AuthLimits {
    pub max_sessions: u32,
    pub max_sessions_per_identity: u32,
    pub max_challenges: u32,
}
impl AuthLimits {
    pub fn valid(self) -> bool {
        (1..=1_000_000).contains(&self.max_sessions)
            && (1..=1024).contains(&self.max_sessions_per_identity)
            && self.max_sessions_per_identity <= self.max_sessions
            && (1..=65_536).contains(&self.max_challenges)
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionStoreError {
    Invalid,
    Unavailable,
    Capacity,
    Conflict,
}
impl fmt::Display for SessionStoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Session store: {self:?}")
    }
}
impl std::error::Error for SessionStoreError {}

pub struct SessionIssue {
    pub id: String,
    pub identity_id: String,
    pub provider_id: String,
    pub provider_subject: String,
    pub mode: String,
    pub token_digest: Vec<u8>,
    pub csrf_secret: String,
    pub ttl_seconds: u32,
    pub identity_expires_at: Option<i64>,
}
pub struct ChallengeIssue {
    pub id: String,
    pub provider_id: String,
    pub mode: String,
    pub transient: Value,
    pub browser_binding_digest: Option<Vec<u8>>,
    pub ttl_seconds: u32,
}
#[derive(Clone)]
pub struct StoredSession {
    pub id: String,
    pub identity_id: String,
    pub provider_id: String,
    pub provider_subject: String,
    pub mode: String,
    pub csrf_secret: String,
    pub expires_at: i64,
    pub revoked_at: Option<i64>,
    pub server_now: i64,
}
impl fmt::Debug for StoredSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StoredSession")
            .field("id", &self.id)
            .field("mode", &self.mode)
            .field("secrets", &"[REDACTED]")
            .finish()
    }
}
pub struct StoredChallenge {
    pub id: String,
    pub provider_id: String,
    pub mode: String,
    pub transient: Value,
    pub expires_at: i64,
    pub server_now: i64,
}
impl fmt::Debug for StoredChallenge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StoredChallenge")
            .field("id", &self.id)
            .field("mode", &self.mode)
            .field("secrets", &"[REDACTED]")
            .finish()
    }
}
fn sized(value: &str, max: usize) -> bool {
    !value.is_empty() && value.len() <= max
}
fn session(row: PgRow) -> StoredSession {
    StoredSession {
        id: row.get("id"),
        identity_id: row.get("identity_id"),
        provider_id: row.get("provider_id"),
        provider_subject: row.get("provider_subject"),
        mode: row.get("mode"),
        csrf_secret: row.get("csrf_secret"),
        expires_at: row.get("expiry"),
        revoked_at: row.get("revocation"),
        server_now: row.get("server_now"),
    }
}
fn write_error(error: sqlx::Error) -> SessionStoreError {
    if error
        .as_database_error()
        .is_some_and(|e| e.is_unique_violation())
    {
        SessionStoreError::Conflict
    } else {
        SessionStoreError::Unavailable
    }
}
async fn lock_installation(connection: &mut PgConnection) -> Result<(), SessionStoreError> {
    let row = sqlx::query(
        "SELECT singleton FROM openmis_control.installation WHERE singleton FOR UPDATE",
    )
    .fetch_optional(connection)
    .await
    .map_err(|_| SessionStoreError::Unavailable)?;
    if row.is_some() {
        Ok(())
    } else {
        Err(SessionStoreError::Unavailable)
    }
}

impl ControlStore {
    pub async fn issue_session(
        &self,
        input: SessionIssue,
        limits: AuthLimits,
    ) -> Result<StoredSession, SessionStoreError> {
        if !limits.valid()
            || !sized(&input.id, 512)
            || !sized(&input.identity_id, 512)
            || !sized(&input.provider_id, 128)
            || !sized(&input.provider_subject, 4096)
            || input.identity_expires_at.is_some_and(|v| v <= 0)
            || !matches!(input.mode.as_str(), "cookie" | "bearer")
            || input.token_digest.len() != 32
            || !sized(&input.csrf_secret, 4096)
            || !(1..=86400).contains(&input.ttl_seconds)
        {
            return Err(SessionStoreError::Invalid);
        }
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|_| SessionStoreError::Unavailable)?;
        lock_installation(&mut tx).await?;
        sqlx::query("DELETE FROM openmis_control.session WHERE expires_at<=clock_timestamp() OR revoked_at IS NOT NULL").execute(&mut *tx).await.map_err(|_|SessionStoreError::Unavailable)?;
        let row=sqlx::query("SELECT count(*) AS total,count(*) FILTER (WHERE identity_id=$1) AS personal FROM openmis_control.session").bind(&input.identity_id).fetch_one(&mut *tx).await.map_err(|_|SessionStoreError::Unavailable)?;
        if row.get::<i64, _>("total") >= i64::from(limits.max_sessions)
            || row.get::<i64, _>("personal") >= i64::from(limits.max_sessions_per_identity)
        {
            return Err(SessionStoreError::Capacity);
        }
        let row=sqlx::query("WITH t AS (SELECT clock_timestamp() AS now) INSERT INTO openmis_control.session(id,identity_id,provider_id,mode,token_digest,csrf_secret,created_at,expires_at,provider_subject) SELECT $1,$2,$3,$4,$5,$6,t.now,LEAST(t.now+($7::bigint*interval '1 second'),to_timestamp($9::bigint)),$8 FROM t RETURNING id,identity_id,provider_id,provider_subject,mode,csrf_secret,floor(extract(epoch FROM expires_at))::bigint AS expiry,floor(extract(epoch FROM revoked_at))::bigint AS revocation,floor(extract(epoch FROM clock_timestamp()))::bigint AS server_now")
            .bind(input.id).bind(input.identity_id).bind(input.provider_id).bind(input.mode).bind(input.token_digest).bind(input.csrf_secret).bind(i64::from(input.ttl_seconds)).bind(input.provider_subject).bind(input.identity_expires_at).fetch_one(&mut *tx).await.map_err(write_error)?;
        tx.commit()
            .await
            .map_err(|_| SessionStoreError::Unavailable)?;
        Ok(session(row))
    }
    pub async fn lookup_session(
        &self,
        token_digest: &[u8],
    ) -> Result<Option<StoredSession>, SessionStoreError> {
        if token_digest.len() != 32 {
            return Ok(None);
        }
        sqlx::query("SELECT id,identity_id,provider_id,provider_subject,mode,csrf_secret,floor(extract(epoch FROM expires_at))::bigint AS expiry,floor(extract(epoch FROM revoked_at))::bigint AS revocation,floor(extract(epoch FROM clock_timestamp()))::bigint AS server_now FROM openmis_control.session WHERE token_digest=$1 AND provider_subject IS NOT NULL AND revoked_at IS NULL AND expires_at>clock_timestamp()")
            .bind(token_digest).fetch_optional(&self.pool).await.map(|row|row.map(session)).map_err(|_|SessionStoreError::Unavailable)
    }
    pub async fn authentication_time(&self) -> Result<i64, SessionStoreError> {
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
            .fetch_one(&self.pool)
            .await
            .map_err(|_| SessionStoreError::Unavailable)
    }
    /// A compare-and-swap rotation keeps the original absolute expiry. Only one
    /// concurrent refresh wins; revocation and expiry always prevent rotation.
    pub async fn rotate_session(
        &self,
        id: &str,
        old_digest: &[u8],
        new_digest: &[u8],
        csrf_secret: &str,
    ) -> Result<Option<StoredSession>, SessionStoreError> {
        if old_digest.len() != 32 || new_digest.len() != 32 || !sized(csrf_secret, 4096) {
            return Err(SessionStoreError::Invalid);
        }
        sqlx::query("UPDATE openmis_control.session SET token_digest=$3,csrf_secret=$4 WHERE id=$1 AND token_digest=$2 AND provider_subject IS NOT NULL AND revoked_at IS NULL AND expires_at>clock_timestamp() RETURNING id,identity_id,provider_id,provider_subject,mode,csrf_secret,floor(extract(epoch FROM expires_at))::bigint AS expiry,floor(extract(epoch FROM revoked_at))::bigint AS revocation,floor(extract(epoch FROM clock_timestamp()))::bigint AS server_now")
            .bind(id).bind(old_digest).bind(new_digest).bind(csrf_secret).fetch_optional(&self.pool).await.map(|row|row.map(session)).map_err(write_error)
    }
    pub async fn revoke_session(&self, id: &str) -> Result<(), SessionStoreError> {
        sqlx::query("UPDATE openmis_control.session SET revoked_at=coalesce(revoked_at,clock_timestamp()) WHERE id=$1").bind(id).execute(&self.pool).await.map_err(|_|SessionStoreError::Unavailable)?;
        Ok(())
    }
    pub async fn issue_challenge(
        &self,
        input: ChallengeIssue,
        limits: AuthLimits,
    ) -> Result<(), SessionStoreError> {
        let fields = input
            .transient
            .as_object()
            .ok_or(SessionStoreError::Invalid)?;
        if !limits.valid()
            || !sized(&input.id, 512)
            || !sized(&input.provider_id, 128)
            || !matches!(input.mode.as_str(), "cookie" | "bearer")
            || !(1..=600).contains(&input.ttl_seconds)
            || (input.mode == "cookie") != input.browser_binding_digest.is_some()
            || input
                .browser_binding_digest
                .as_ref()
                .is_some_and(|d| d.len() != 32)
            || fields.len() != 3
            || !["state", "nonce", "pkce_verifier"].iter().all(|key| {
                fields
                    .get(*key)
                    .and_then(Value::as_str)
                    .is_some_and(|v| sized(v, 4096))
            })
        {
            return Err(SessionStoreError::Invalid);
        }
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|_| SessionStoreError::Unavailable)?;
        lock_installation(&mut tx).await?;
        sqlx::query("DELETE FROM openmis_control.login_challenge WHERE expires_at<=clock_timestamp() OR consumed_at IS NOT NULL").execute(&mut *tx).await.map_err(|_|SessionStoreError::Unavailable)?;
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM openmis_control.login_challenge")
            .fetch_one(&mut *tx)
            .await
            .map_err(|_| SessionStoreError::Unavailable)?;
        if count >= i64::from(limits.max_challenges) {
            return Err(SessionStoreError::Capacity);
        }
        sqlx::query("WITH t AS (SELECT clock_timestamp() AS now) INSERT INTO openmis_control.login_challenge(id,provider_id,mode,transient,browser_binding_digest,created_at,expires_at) SELECT $1,$2,$3,$4,$5,t.now,t.now+($6::bigint*interval '1 second') FROM t")
            .bind(input.id).bind(input.provider_id).bind(input.mode).bind(input.transient).bind(input.browser_binding_digest).bind(i64::from(input.ttl_seconds)).execute(&mut *tx).await.map_err(write_error)?;
        tx.commit()
            .await
            .map_err(|_| SessionStoreError::Unavailable)?;
        Ok(())
    }
    pub async fn claim_challenge(
        &self,
        id: &str,
        browser_binding_digest: Option<&[u8]>,
    ) -> Result<Option<StoredChallenge>, SessionStoreError> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|_| SessionStoreError::Unavailable)?;
        let row=sqlx::query("SELECT id,provider_id,mode,transient,floor(extract(epoch FROM expires_at))::bigint AS expiry,floor(extract(epoch FROM clock_timestamp()))::bigint AS server_now FROM openmis_control.login_challenge WHERE id=$1 AND browser_binding_digest IS NOT DISTINCT FROM $2 AND consumed_at IS NULL AND expires_at>clock_timestamp() FOR UPDATE")
            .bind(id.to_owned()).bind(browser_binding_digest.map(<[u8]>::to_vec)).fetch_optional(&mut *tx).await.map_err(|_|SessionStoreError::Unavailable)?;
        let Some(row) = row else {
            return Ok(None);
        };
        sqlx::query("UPDATE openmis_control.login_challenge SET consumed_at=clock_timestamp(),transient='{}'::jsonb WHERE id=$1").bind(id.to_owned()).execute(&mut *tx).await.map_err(|_|SessionStoreError::Unavailable)?;
        tx.commit()
            .await
            .map_err(|_| SessionStoreError::Unavailable)?;
        Ok(Some(StoredChallenge {
            id: row.get("id"),
            provider_id: row.get("provider_id"),
            mode: row.get("mode"),
            transient: row.get("transient"),
            expires_at: row.get("expiry"),
            server_now: row.get("server_now"),
        }))
    }
}
