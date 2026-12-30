//! Pinned native identifiers, with read-only previews before durable intent.
use chrono::{DateTime, Datelike, Utc};
use sqlx::{PgConnection, Row};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AllocationError {
    Invalid,
    Unavailable,
    Changed,
    Unsupported,
    Exhausted,
    Busy,
}
impl std::fmt::Display for AllocationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Native allocation: {self:?}")
    }
}
impl std::error::Error for AllocationError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum NativeSequence {
    PermId,
    Space,
    Project,
    Collection,
    Object,
    Dataset,
    CollectionProperty,
    ObjectProperty,
    DatasetProperty,
    DatasetCode,
    Person,
    AuthorizationGroup,
    RoleAssignment,
    ObjectRelation,
    Deletion,
    Message,
    ObjectType,
    CollectionType,
    DatasetType,
    PropertyType,
    ObjectAssignment,
    CollectionAssignment,
    DatasetAssignment,
    Vocabulary,
    VocabularyTerm,
    MetadataEvent,
    PathinfoDataset,
    PathinfoFile,
}
impl NativeSequence {
    pub fn name(self) -> &'static str {
        match self {
            Self::PermId => "public.perm_id_seq",
            Self::Space => "public.space_id_seq",
            Self::Project => "public.project_id_seq",
            Self::Collection => "public.experiment_id_seq",
            Self::Object => "public.sample_id_seq",
            Self::Dataset => "public.data_id_seq",
            Self::CollectionProperty => "public.experiment_property_id_seq",
            Self::ObjectProperty => "public.sample_property_id_seq",
            Self::DatasetProperty => "public.data_set_property_id_seq",
            Self::DatasetCode => "public.code_seq",
            Self::Person => "public.person_id_seq",
            Self::AuthorizationGroup => "public.authorization_group_id_seq",
            Self::RoleAssignment => "public.role_assignment_id_seq",
            Self::ObjectRelation => "public.sample_relationship_id_seq",
            Self::Deletion => "public.deletion_id_seq",
            Self::Message => "public.messages_id_seq",
            Self::ObjectType => "public.sample_type_id_seq",
            Self::CollectionType => "public.experiment_type_id_seq",
            Self::DatasetType => "public.data_set_type_id_seq",
            Self::PropertyType => "public.property_type_id_seq",
            Self::ObjectAssignment => "public.stpt_id_seq",
            Self::CollectionAssignment => "public.etpt_id_seq",
            Self::DatasetAssignment => "public.dstpt_id_seq",
            Self::Vocabulary => "public.controlled_vocabulary_id_seq",
            Self::VocabularyTerm => "public.cvte_id_seq",
            Self::MetadataEvent => "public.event_id_seq",
            Self::PathinfoDataset => "public.data_sets_id_seq",
            Self::PathinfoFile => "public.data_set_files_id_seq",
        }
    }
}
/// Uses the verified UTC native profile. The timestamp is the native transaction
/// timestamp truncated to milliseconds; it is not supplied by an HTTP client.
pub fn format_perm_id(epoch_millis: i64, sequence: i64) -> Result<String, AllocationError> {
    if epoch_millis < 0 || sequence <= 0 {
        return Err(AllocationError::Invalid);
    }
    let timestamp =
        DateTime::<Utc>::from_timestamp_millis(epoch_millis).ok_or(AllocationError::Invalid)?;
    if timestamp.year() > 9999 {
        return Err(AllocationError::Invalid);
    }
    Ok(format!(
        "{}-{sequence}",
        timestamp.format("%Y%m%d%H%M%S%3f")
    ))
}

#[derive(Debug)]
pub struct SequencePreview {
    sequence: NativeSequence,
    previous: (i64, bool),
    values: Vec<i64>,
    transaction: (i32, String),
    lock_key: i64,
}
impl SequencePreview {
    pub fn values(&self) -> &[i64] {
        &self.values
    }
    /// Trusted worker only, after the operation's chosen identifiers and native
    /// participants have been persisted. A mismatch fails; no alternate IDs are
    /// substituted. PostgreSQL sequence advances remain observable after rollback.
    pub async fn consume_in(self, connection: &mut PgConnection) -> Result<(), AllocationError> {
        if transaction_identity(connection).await? != self.transaction {
            return Err(AllocationError::Changed);
        }
        let held:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM pg_locks WHERE locktype='advisory' AND pid=pg_backend_pid() AND granted AND mode='ExclusiveLock' AND classid::bigint=(($1::bigint >> 32) & 4294967295) AND objid::bigint=($1::bigint & 4294967295) AND objsubid=1)")
            .bind(self.lock_key).fetch_one(&mut *connection).await.map_err(|_|AllocationError::Unavailable)?;
        if !held {
            return Err(AllocationError::Changed);
        }
        if state(connection, self.sequence).await? != self.previous {
            return Err(AllocationError::Changed);
        }
        let actual: Vec<i64> =
            sqlx::query_scalar("SELECT nextval($1::regclass) FROM generate_series(1,$2::integer)")
                .bind(self.sequence.name())
                .bind(self.values.len() as i32)
                .fetch_all(connection)
                .await
                .map_err(|_| AllocationError::Unavailable)?;
        if actual != self.values {
            return Err(AllocationError::Changed);
        }
        Ok(())
    }
}
async fn state(
    connection: &mut PgConnection,
    sequence: NativeSequence,
) -> Result<(i64, bool), AllocationError> {
    // Enum-selected catalog identifiers only; never interpolate caller text.
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT last_value,is_called FROM {}",
        sequence.name()
    )))
    .fetch_one(connection)
    .await
    .map_err(|_| AllocationError::Unavailable)
}
async fn transaction_identity(
    connection: &mut PgConnection,
) -> Result<(i32, String), AllocationError> {
    sqlx::query_as("SELECT pg_backend_pid(),pg_current_xact_id()::text")
        .fetch_one(connection)
        .await
        .map_err(|_| AllocationError::Unavailable)
}
/// The caller retains the transaction and acquires multiple sequence locks in
/// NativeSequence order. Generation fencing excludes uncoordinated native writers.
/// Planning never calls nextval and therefore has no native allocation effect.
pub async fn preview_sequence_in(
    connection: &mut PgConnection,
    sequence: NativeSequence,
    count: u32,
) -> Result<SequencePreview, AllocationError> {
    // A reconciled metadata bundle can contain more than 4096 terms or
    // assignments. Ordinary record-operation allocation limits stay unchanged.
    let maximum = if matches!(
        sequence,
        NativeSequence::ObjectType
            | NativeSequence::CollectionType
            | NativeSequence::DatasetType
            | NativeSequence::PropertyType
            | NativeSequence::ObjectAssignment
            | NativeSequence::CollectionAssignment
            | NativeSequence::DatasetAssignment
            | NativeSequence::Vocabulary
            | NativeSequence::VocabularyTerm
            | NativeSequence::MetadataEvent
            | NativeSequence::PathinfoFile
    ) {
        65_536
    } else {
        4096
    };
    if !(1..=maximum).contains(&count) {
        return Err(AllocationError::Invalid);
    }
    let lock_key: i64 =
        sqlx::query_scalar("SELECT hashtextextended('openmis:native-sequence:'||$1,0)")
            .bind(sequence.name())
            .fetch_one(&mut *connection)
            .await
            .map_err(|_| AllocationError::Unavailable)?;
    // Admission also owns a control-store lock. Never wait here for a native
    // operation that needs that control lock to decide/publish its own work.
    let acquired: bool = sqlx::query_scalar("SELECT pg_try_advisory_xact_lock($1)")
        .bind(lock_key)
        .fetch_one(&mut *connection)
        .await
        .map_err(|_| AllocationError::Unavailable)?;
    if !acquired {
        return Err(AllocationError::Busy);
    }
    let settings=sqlx::query("SELECT seqincrement,seqcache,seqcycle,seqmin,seqmax FROM pg_sequence WHERE seqrelid=$1::regclass")
        .bind(sequence.name()).fetch_one(&mut *connection).await.map_err(|_|AllocationError::Unavailable)?;
    if settings.get::<i64, _>("seqincrement") != 1
        || settings.get::<i64, _>("seqcache") != 1
        || settings.get::<bool, _>("seqcycle")
        || settings.get::<i64, _>("seqmin") != 1
    {
        return Err(AllocationError::Unsupported);
    }
    let previous = state(connection, sequence).await?;
    let first = previous
        .0
        .checked_add(i64::from(previous.1))
        .ok_or(AllocationError::Exhausted)?;
    let last = first
        .checked_add(i64::from(count) - 1)
        .ok_or(AllocationError::Exhausted)?;
    if first < 1 || last > settings.get::<i64, _>("seqmax") {
        return Err(AllocationError::Exhausted);
    }
    let transaction = transaction_identity(connection).await?;
    Ok(SequencePreview {
        sequence,
        previous,
        values: (first..=last).collect(),
        transaction,
        lock_key,
    })
}
