//! Durable staging identities and progress. These trusted worker methods require
//! canonical target authorization by the server. A chunk receipt is recorded only
//! after verified bytes are durable; this store never writes or publishes bytes.
mod progress;
mod publication;
pub(crate) use publication::{check_commit_in, publish_in};
mod reads;
use crate::{control::ControlStore, operation};
use openmis_domain::transfer::{FileInput, Limits, Manifest, State};
pub use progress::ChunkReceipt;
pub(crate) use reads::decode_manifest;
pub use reads::{AcceptedChunk, ChunkPage};
mod published;
pub use published::{PublishedKind, PublishedResource};
mod result_intent;
mod stopping;
pub use result_intent::PublicationIntent;
pub use stopping::{ExpiryCandidate, ExpiryCursor, ExpiryPage, StopError, StopLimits};
/// Native AFS worker format requires atomically published file identity bindings.
pub const AFS_PUBLICATION_FORMAT: &str = "openmis.afs-transfer/1";
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{PgConnection, Row};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Invalid,
    NotFound,
    Conflict,
    Precondition,
    Expired,
    Capacity,
    Unavailable,
    StaleOwner,
    StaleCursor,
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Transfer store: {self:?}")
    }
}
impl std::error::Error for Error {}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Owner {
    pub kind: String,
    pub id: String,
}
#[derive(Debug, Clone)]
pub struct Transfer {
    pub id: String,
    pub principal: String,
    pub identity: Value,
    pub manifest: Manifest,
    pub owner: Owner,
    pub resource: String,
    pub staging_key: String,
    pub manifest_revision: String,
    pub created_at: i64,
    pub expires_at: i64,
    pub state: State,
    pub received_chunks: u64,
    pub version: i64,
    pub operation_id: Option<String>,
}
/// Exact typed wire request, including file order and optional process context.
/// Neither `identity` nor `owner` may come from an unvalidated JSON request.
pub struct Create<'a> {
    pub principal: &'a str,
    pub key: &'a str,
    pub identity: &'a Value,
    pub manifest: &'a Manifest,
    pub owner: &'a Owner,
    pub resource: &'a str,
    pub now: i64,
    pub lifetime_seconds: i64,
    pub epoch: i64,
    pub max_pending: i64,
}
fn fail(_: sqlx::Error) -> Error {
    Error::Unavailable
}
fn identifier(s: &str) -> Result<(), Error> {
    if s.is_empty() || s.len() > 512 || s.chars().any(char::is_control) {
        Err(Error::Invalid)
    } else {
        Ok(())
    }
}
fn digest(s: &str) -> Result<(), Error> {
    if s.len() == 64
        && s.bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
    {
        Ok(())
    } else {
        Err(Error::Invalid)
    }
}
fn json_valid(v: &Value) -> bool {
    match v {
        Value::String(s) => !s.contains('\0'),
        Value::Array(a) => a.iter().all(json_valid),
        Value::Object(o) => o.iter().all(|(k, v)| !k.contains('\0') && json_valid(v)),
        _ => true,
    }
}
async fn generation(c: &mut PgConnection, epoch: i64) -> Result<(), Error> {
    operation::owner(c, epoch, true).await.map_err(|e| {
        if e == operation::OperationError::StaleOwner {
            Error::StaleOwner
        } else {
            Error::Unavailable
        }
    })
}
mod creation;
