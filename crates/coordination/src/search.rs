//! Private, disposable search projections. A candidate is never an access grant.
mod rows;
mod state;
mod writes;
use openmis_domain::search::{Record, Schema};
pub use rows::{Candidate, CandidateQuery};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchError {
    Invalid,
    Unavailable,
    Capacity,
    Busy,
    Stale,
}
impl std::fmt::Display for SearchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Search projection: {self:?}")
    }
}
impl std::error::Error for SearchError {}
impl From<sqlx::Error> for SearchError {
    fn from(_: sqlx::Error) -> Self {
        Self::Unavailable
    }
}
impl From<openmis_domain::search::Error> for SearchError {
    fn from(_: openmis_domain::search::Error) -> Self {
        Self::Invalid
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stamp {
    pub generation: String,
    pub epoch: i64,
    pub legacy_revision: i64,
    pub publication_revision: i64,
    pub projection_step: i64,
    // None is the original installation-wide proof used by capabilities
    // and free text. A selective proof includes the wildcard clock.
    fields: Option<Vec<String>>,
    field_revision: i64,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Readiness {
    Unavailable,
    Rebuilding,
    Ready(Stamp),
}
#[derive(Debug, Clone)]
pub struct Lease {
    installation: String,
    generation: String,
    epoch: i64,
    legacy_revision: i64,
    token: String,
    step: i64,
    pub checkpoint: Option<Value>,
    pub scan_complete: bool,
}
impl Lease {
    pub fn generation(&self) -> &str {
        &self.generation
    }
}
#[derive(Debug, Clone)]
pub struct Pending {
    pub operation: String,
    pub scopes: Vec<String>,
}
pub struct Document {
    pub record: Record,
    pub source_revision: String,
}
pub struct Batch<'a> {
    pub upserts: &'a [Document],
    pub deletes: &'a [(String, String)],
    pub acknowledged: &'a [String],
    pub checkpoint: Option<&'a Value>,
    pub scan_complete: bool,
    pub schema: &'a Schema,
}
fn valid_id(id: &str, max: usize) -> bool {
    !id.is_empty() && id.len() <= max && !id.contains('\0')
}
fn valid_kind(kind: &str) -> bool {
    matches!(
        kind,
        "spaces" | "projects" | "collections" | "objects" | "datasets"
    )
}
