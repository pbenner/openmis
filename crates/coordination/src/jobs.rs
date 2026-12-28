//! Durable request dispatch. A queued request is not yet an accepted mutation;
//! workers link its validated operation atomically with native participant intent.
mod claim;
pub(crate) mod control;
mod queue;
mod receipts;
use crate::{
    control::ControlStore,
    operation::{OperationError, OperationRecord, OperationRequest},
};
pub use receipts::QueuedReceipt;
use sqlx::{PgConnection, Row, postgres::PgRow};
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobError {
    Invalid,
    Unavailable,
    Conflict,
    Capacity,
    StaleClaim,
}
impl fmt::Display for JobError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Job: {self:?}")
    }
}
impl std::error::Error for JobError {}
impl From<OperationError> for JobError {
    fn from(e: OperationError) -> Self {
        match e {
            OperationError::Invalid => Self::Invalid,
            OperationError::Conflict => Self::Conflict,
            OperationError::Capacity => Self::Capacity,
            OperationError::StaleOwner => Self::StaleClaim,
            _ => Self::Unavailable,
        }
    }
}
#[derive(Debug, Clone, Copy)]
pub struct JobLimits {
    pub max_pending: u32,
    pub max_running: u32,
    pub max_request_bytes: u32,
    pub lease_seconds: u32,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobState {
    Queued,
    Running,
    Recovering,
    Completed,
    Rejected,
}
#[derive(Debug, Clone)]
pub struct JobRecord {
    pub id: String,
    pub kind: String,
    pub operation_id: Option<String>,
    pub state: JobState,
    pub epoch: i64,
    pub attempt: i64,
    pub progress: u16,
    pub revision: i64,
    pub error_code: Option<String>,
}
pub enum Submission {
    Job(JobRecord),
    ExistingOperation(Box<OperationRecord>),
}
pub struct JobClaim {
    record: JobRecord,
    owner: String,
    request: Option<OperationRequest>,
}
impl fmt::Debug for JobClaim {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("JobClaim")
            .field("record", &self.record)
            .field("request", &"[REDACTED]")
            .finish()
    }
}
impl JobClaim {
    pub fn id(&self) -> &str {
        &self.record.id
    }
    pub fn epoch(&self) -> i64 {
        self.record.epoch
    }
    pub fn attempt(&self) -> i64 {
        self.record.attempt
    }
    pub fn kind(&self) -> &str {
        &self.record.kind
    }
    pub fn operation_id(&self) -> Option<&str> {
        self.record.operation_id.as_deref()
    }
    /// Only a fresh admission claim exposes business input. Fenced recovery gets
    /// an operation ID and must follow its decision without resubmitting writes.
    pub fn request(&self) -> Result<&OperationRequest, JobError> {
        self.request.as_ref().ok_or(JobError::Invalid)
    }
}
#[derive(Clone)]
pub struct JobQueue {
    pub(crate) store: ControlStore,
    limits: JobLimits,
}
impl JobQueue {
    pub fn new(store: ControlStore, limits: JobLimits) -> Result<Self, JobError> {
        if !(1..=1_000_000).contains(&limits.max_pending)
            || !(1..=4096).contains(&limits.max_running)
            || !(1..=2_147_483_648).contains(&limits.max_request_bytes)
            || !(1..=3600).contains(&limits.lease_seconds)
        {
            return Err(JobError::Invalid);
        }
        Ok(Self { store, limits })
    }
    pub fn lease_seconds(&self) -> u32 {
        self.limits.lease_seconds
    }
}
fn token(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b':' | b'.'))
}
fn error_code(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}
fn decode(row: &PgRow) -> Result<JobRecord, JobError> {
    Ok(JobRecord {
        id: row.get("id"),
        kind: row.get("kind"),
        operation_id: row.get("operation_id"),
        state: match row.get::<&str, _>("state") {
            "queued" => JobState::Queued,
            "running" => JobState::Running,
            "recovering" => JobState::Recovering,
            "completed" => JobState::Completed,
            "rejected" => JobState::Rejected,
            _ => return Err(JobError::Unavailable),
        },
        epoch: row.get("epoch"),
        attempt: row.get("attempt"),
        progress: u16::try_from(row.get::<i32, _>("progress"))
            .map_err(|_| JobError::Unavailable)?,
        revision: row.get("revision"),
        error_code: row.get("error_code"),
    })
}
async fn load(connection: &mut PgConnection, id: &str) -> Result<JobRecord, JobError> {
    let row = sqlx::query("SELECT * FROM openmis_control.job WHERE id=$1")
        .bind(id)
        .fetch_one(connection)
        .await
        .map_err(|_| JobError::Unavailable)?;
    decode(&row)
}
