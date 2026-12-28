//! Internal canonical record types and the injected publication boundary.
use crate::openbis_7_0::{NativeRecord, properties::combine_revision};
use openmis_domain::entities::{
    dataset::Dataset,
    organization::{Project, Space},
    research::{Collection, Object},
};
use std::{future::Future, time::Duration};

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
pub enum RecordKind {
    Spaces,
    Projects,
    Collections,
    Objects,
    Datasets,
}
impl RecordKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Spaces => "spaces",
            Self::Projects => "projects",
            Self::Collections => "collections",
            Self::Objects => "objects",
            Self::Datasets => "datasets",
        }
    }
    pub(super) fn metadata_kind(self) -> Option<openmis_domain::metadata::definitions::EntityKind> {
        use openmis_domain::metadata::definitions::EntityKind::*;
        match self {
            Self::Collections => Some(Collection),
            Self::Objects => Some(Object),
            Self::Datasets => Some(Dataset),
            _ => None,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadError {
    Invalid,
    NotFound,
    Unavailable,
    Capacity,
    StaleCursor,
}
impl std::fmt::Display for ReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Canonical read: {self:?}")
    }
}
impl std::error::Error for ReadError {}

/// A control-store implementation must bound wait/concurrency, reject unsettled
/// publication, and verify identical ownership and versions at finish. A permit
/// is consumed exactly once. The adapter returns nothing on either failure.
pub trait ReadBarrier: Send + Sync {
    type Permit: Send + Sync;
    fn enter(
        &self,
        resources: Vec<String>,
    ) -> impl Future<Output = Result<Self::Permit, ReadError>> + Send;
    fn revision<'a>(&self, permit: &'a Self::Permit) -> &'a str;
    /// Only query-domain, definition and access versions; independent of which
    /// individual records happen to be present on this page.
    fn cursor_revision<'a>(&self, permit: &'a Self::Permit) -> &'a str;
    /// Stable per-record publication version, restricted to resources already
    /// covered by this permit. Excludes list/query scopes and unrelated records.
    fn record_revision(
        &self,
        permit: &Self::Permit,
        resources: &[String],
    ) -> Result<String, ReadError>;
    fn finish(&self, permit: Self::Permit) -> impl Future<Output = Result<(), ReadError>> + Send;
}
#[derive(Debug, Clone, Copy)]
pub struct ReadSettings {
    pub max_page_size: u32,
    pub max_scan: u32,
    pub max_native_bytes: usize,
    pub deadline: Duration,
}
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cursor {
    pub(super) after: i64,
    pub(super) kind: RecordKind,
    pub(super) principal: String,
    pub(super) revision: String,
}
#[derive(Debug, Clone)]
pub struct Browse {
    pub after: Option<Cursor>,
    pub limit: u32,
}
impl Browse {
    pub fn first(limit: u32) -> Self {
        Self { after: None, limit }
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CanonicalRecord {
    Space(NativeRecord<Space>),
    Project(NativeRecord<Project>),
    Collection(NativeRecord<Collection>),
    Object(NativeRecord<Object>),
    Dataset(NativeRecord<Dataset>),
}
macro_rules! record_field {
    ($self:expr,$field:ident) => {
        match $self {
            CanonicalRecord::Space(r) => &r.entity.$field,
            CanonicalRecord::Project(r) => &r.entity.$field,
            CanonicalRecord::Collection(r) => &r.entity.$field,
            CanonicalRecord::Object(r) => &r.entity.$field,
            CanonicalRecord::Dataset(r) => &r.entity.$field,
        }
    };
}
impl CanonicalRecord {
    pub fn id(&self) -> &str {
        record_field!(self, id)
    }
    pub fn revision(&self) -> &str {
        record_field!(self, revision)
    }
    pub(super) fn add_revision(&mut self, revision: &str) {
        let current = match self {
            Self::Space(r) => &mut r.entity.revision,
            Self::Project(r) => &mut r.entity.revision,
            Self::Collection(r) => &mut r.entity.revision,
            Self::Object(r) => &mut r.entity.revision,
            Self::Dataset(r) => &mut r.entity.revision,
        };
        *current = combine_revision(current, revision);
    }
}
#[derive(Debug)]
pub struct RecordPage {
    pub items: Vec<CanonicalRecord>,
    pub next: Option<Cursor>,
    pub revision: String,
}

/// Stable resource names shared with native mutation participants. IDs are length
/// framed so punctuation cannot alias a different record or query domain.
pub fn record_resource(kind: RecordKind, id: &str) -> String {
    format!("record:{}:{}:{id}", kind.name(), id.len())
}
pub fn query_resource(kind: RecordKind) -> String {
    format!("records:{}", kind.name())
}
pub const DEFINITION_RESOURCE: &str = "native:definitions";
pub const ACCESS_RESOURCE: &str = "native:access";
