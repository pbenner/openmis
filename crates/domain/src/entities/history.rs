//! Native history describes validity intervals, not a reconstructed event log.
//! A missing author stays missing; the reader is never substituted as author.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryEntry {
    pub id: String,
    pub entity_kind: String,
    pub entity_id: String,
    pub actor_id: Option<String>,
    pub valid_from_unix_micros: i64,
    pub valid_until_unix_micros: Option<i64>,
    pub change: HistoryChange,
    pub provenance: NativeHistoryOrigin,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeHistoryOrigin {
    pub table: String,
    pub technical_id: i64,
    pub current_property: bool,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HistoryValue {
    Text(String),
    VocabularyLabel(String),
    Object(String),
    Json(String),
    Array(Vec<Option<String>>),
    RedactedReference,
    Absent,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HistoryChange {
    Property {
        code: String,
        datatype: String,
        value: HistoryValue,
    },
    Relationship {
        relation: Option<String>,
        ordinal: Option<i32>,
        native_kind: Option<String>,
        related_id: Option<String>,
        annotations_json: Option<String>,
        redacted: bool,
    },
    ContentCopy {
        content_copy_id: Option<String>,
        external_code: Option<String>,
        path: Option<String>,
        git_commit_hash: Option<String>,
        git_repository_id: Option<String>,
        external_management_id: Option<String>,
        external_management_code: Option<String>,
        external_management_label: Option<String>,
        external_management_address: Option<String>,
    },
}
