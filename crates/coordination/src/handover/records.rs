use serde::{Deserialize, Serialize};
use sqlx::{Row, postgres::PgRow};
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Family {
    Openbis,
    Openmis,
}
impl Family {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Openbis => "openbis",
            Self::Openmis => "openmis",
        }
    }
    pub(super) fn parse(value: &str) -> Result<Self, HandoverError> {
        match value {
            "openbis" => Ok(Self::Openbis),
            "openmis" => Ok(Self::Openmis),
            _ => Err(HandoverError::StaleOwner),
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HandoverState {
    DrainingLegacy,
    LegacyFenced,
    OpenmisVerifying,
    OpenmisActive,
    DrainingOpenmis,
    OpenmisFenced,
    LegacyVerifying,
    LegacyActive,
    Blocked,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandoverRequest {
    pub target_family: Family,
    pub expected_epoch: i64,
    pub compatibility_report_id: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Handover {
    pub id: String,
    pub superseded_by: Option<String>,
    pub revision: i64,
    pub source_family: Family,
    pub target_family: Family,
    pub old_epoch: i64,
    pub new_epoch: Option<i64>,
    pub compatibility_report_id: String,
    pub state: HandoverState,
    pub verified_checks: serde_json::Value,
    pub blocking_reasons: Vec<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Blocker {
    pub check: String,
    pub count: i64,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandoverError {
    Invalid,
    Unavailable,
    Conflict,
    StaleOwner,
    Busy,
    NotFound,
    Unsettled,
    Incomplete,
    WrongIdentity,
}
impl std::fmt::Display for HandoverError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Handover: {self:?}")
    }
}
impl std::error::Error for HandoverError {}
pub(crate) fn decode(row: &PgRow) -> Result<Handover, HandoverError> {
    Ok(Handover {
        id: row.get("id"),
        superseded_by: row.get("superseded_by"),
        revision: row.get("revision"),
        source_family: Family::parse(row.get("source_family"))?,
        target_family: Family::parse(row.get("target_family"))?,
        old_epoch: row.get("old_epoch"),
        new_epoch: row.get("new_epoch"),
        compatibility_report_id: row.get("compatibility_report_id"),
        state: serde_json::from_value(serde_json::Value::String(row.get("state")))
            .map_err(|_| HandoverError::Unavailable)?,
        verified_checks: row.get("verified_checks"),
        blocking_reasons: serde_json::from_value(row.get("blocking_reasons"))
            .map_err(|_| HandoverError::Unavailable)?,
    })
}
