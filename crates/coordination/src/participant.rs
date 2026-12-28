//! Durable participant inventory and preparation/resolution evidence. Admission is
//! recorded in the operation-intent transaction, before any native connection writes.
mod inventory;
mod postgres;
mod recovery;
use crate::{
    control::ControlStore,
    operation::{self, DecisionPermit, OperationError, OperationState, Outcome},
};
pub use inventory::PgInventory;
pub use postgres::{
    PgParticipant, PgParticipantSettings, PgValidationTransaction, PgWriteTransaction,
};
pub use recovery::{PgRecoveryParticipant, PgRecoverySettings, RecoveryState};
use sqlx::{PgConnection, Row};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParticipantError {
    Invalid,
    Unavailable,
    UnsafePrincipal,
    WrongIdentity,
    Capacity,
    Conflict,
    StaleOwner,
    UnknownOutcome,
    IntegrityIncident,
}
impl fmt::Display for ParticipantError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Participant: {self:?}")
    }
}
impl std::error::Error for ParticipantError {}
impl From<OperationError> for ParticipantError {
    fn from(error: OperationError) -> Self {
        match error {
            OperationError::StaleOwner => Self::StaleOwner,
            OperationError::Capacity => Self::Capacity,
            OperationError::Invalid => Self::Invalid,
            _ => Self::Unavailable,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParticipantState {
    Declared,
    Preparing,
    Prepared,
    Committed,
    Aborted,
    Unknown,
}
#[derive(Debug, Clone)]
pub(crate) struct PgAdmission {
    pub system_identifier: String,
    pub database: String,
    pub role: String,
    pub budget: u32,
    pub prepared: BTreeSet<String>,
}
/// Constructed only from verified participant drivers, not deserializable request data.
#[derive(Debug, Clone)]
pub struct ParticipantAdmission {
    pub(crate) resource: String,
    pub(crate) postgres: Option<PgAdmission>,
    pub(crate) storage: Option<crate::storage_participant::manifest::StorageAdmission>,
}
#[derive(Debug, Clone)]
pub struct ParticipantRecord {
    pub(crate) operation_id: String,
    pub(crate) resource: String,
    pub(crate) kind: String,
    pub(crate) transaction_id: String,
    system_identifier: Option<String>,
    database: Option<String>,
    owner_role: Option<String>,
    pub(crate) generation_epoch: i64,
    full_xid: Option<String>,
    pub(crate) state: ParticipantState,
    pub(crate) storage_identity: Option<serde_json::Value>,
}
impl ParticipantRecord {
    pub fn resource(&self) -> &str {
        &self.resource
    }
    pub fn transaction_id(&self) -> &str {
        &self.transaction_id
    }
    pub fn state(&self) -> ParticipantState {
        self.state
    }
}
fn decode(row: sqlx::postgres::PgRow) -> Result<ParticipantRecord, ParticipantError> {
    Ok(ParticipantRecord {
        operation_id: row.get("operation_id"),
        resource: row.get("resource"),
        kind: row.get("kind"),
        transaction_id: row.get("transaction_id"),
        system_identifier: row.get("system_identifier"),
        database: row.get("database_name"),
        owner_role: row.get("owner_role"),
        generation_epoch: row.get("generation_epoch"),
        full_xid: row.get("full_xid"),
        storage_identity: row.get("storage_identity"),
        state: match row.get::<&str, _>("state") {
            "declared" => ParticipantState::Declared,
            "preparing" => ParticipantState::Preparing,
            "prepared" => ParticipantState::Prepared,
            "committed" => ParticipantState::Committed,
            "aborted" => ParticipantState::Aborted,
            "unknown" => ParticipantState::Unknown,
            _ => return Err(ParticipantError::Unavailable),
        },
    })
}
pub(crate) async fn record(
    connection: &mut PgConnection,
    operation: &str,
    resource: &str,
) -> Result<ParticipantRecord, ParticipantError> {
    let row = sqlx::query(
        "SELECT * FROM openmis_control.participant WHERE operation_id=$1 AND resource=$2",
    )
    .bind(operation)
    .bind(resource)
    .fetch_optional(connection)
    .await
    .map_err(|_| ParticipantError::Unavailable)?
    .ok_or(ParticipantError::Conflict)?;
    decode(row)
}
pub(crate) async fn lock_operation(
    connection: &mut PgConnection,
    id: &str,
    epoch: i64,
    resolving: bool,
) -> Result<(), ParticipantError> {
    let recorded: Option<i64> = sqlx::query_scalar(
        "SELECT owner_epoch FROM openmis_control.operation WHERE id=$1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut *connection)
    .await
    .map_err(|_| ParticipantError::Unavailable)?;
    if recorded != Some(epoch) {
        return Err(ParticipantError::StaleOwner);
    }
    if resolving {
        operation::resolution_owner(connection, epoch, true).await?;
    } else {
        operation::owner(connection, epoch, true).await?;
    }
    crate::jobs::control::guard_operation(connection, id, epoch).await?;
    Ok(())
}

/// Called only inside the fresh operation-intent transaction. All resources are
/// persisted together; a capacity failure rolls back the operation itself.
pub(crate) async fn reserve(
    connection: &mut PgConnection,
    id: &str,
    epoch: i64,
    admissions: &[ParticipantAdmission],
) -> Result<(), OperationError> {
    let mut resources = BTreeSet::new();
    let mut clusters: BTreeMap<&str, (u32, BTreeSet<String>, u32)> = BTreeMap::new();
    if admissions.len() > 256 {
        return Err(OperationError::Invalid);
    }
    for admission in admissions {
        if admission.postgres.is_some() == admission.storage.is_some() {
            return Err(OperationError::Invalid);
        }
        if admission.resource.is_empty()
            || admission.resource.len() > 128
            || !admission
                .resource
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.'))
            || !resources.insert(&admission.resource)
        {
            return Err(OperationError::Invalid);
        }
        if let Some(pg) = &admission.postgres {
            let (budget, prepared, requested) =
                clusters
                    .entry(&pg.system_identifier)
                    .or_insert((pg.budget, BTreeSet::new(), 0));
            if *budget != pg.budget {
                return Err(OperationError::Invalid);
            }
            prepared.extend(pg.prepared.iter().cloned());
            *requested += 1;
        }
    }
    // The operation-intent transaction already holds the short installation row
    // lock. Count the union of durable reservations and observed server GIDs.
    for (cluster, (budget, mut occupied, requested)) in clusters {
        let reservations:Vec<String>=sqlx::query_scalar("SELECT transaction_id FROM openmis_control.participant WHERE system_identifier=$1 AND kind='postgresql' AND state NOT IN ('committed','aborted')").bind(cluster).fetch_all(&mut *connection).await.map_err(|_|OperationError::Unavailable)?;
        occupied.extend(reservations);
        if occupied.len() + requested as usize > budget as usize {
            return Err(OperationError::Capacity);
        }
    }
    let mut ordered: Vec<_> = admissions.iter().collect();
    ordered.sort_by_key(|admission| &admission.resource);
    for (index, admission) in ordered.into_iter().enumerate() {
        let gid = format!("om:{id}:{index}");
        if !valid_gid(&gid) {
            return Err(OperationError::Invalid);
        }
        let pg = admission.postgres.as_ref();
        let binding = admission
            .storage
            .as_ref()
            .map(|s| serde_json::to_value(&s.binding))
            .transpose()
            .map_err(|_| OperationError::Invalid)?;
        sqlx::query("INSERT INTO openmis_control.participant(operation_id,resource,kind,transaction_id,system_identifier,database_name,owner_role,generation_epoch,state,storage_identity) VALUES($1,$2,$3,$4,$5,$6,$7,$8,'declared',$9)")
            .bind(id).bind(&admission.resource).bind(if pg.is_some(){"postgresql"}else{"storage"}).bind(gid).bind(pg.map(|p|&p.system_identifier)).bind(pg.map(|p|&p.database)).bind(pg.map(|p|&p.role)).bind(epoch).bind(binding).execute(&mut *connection).await.map_err(|_|OperationError::Unavailable)?;
        if let Some(storage) = &admission.storage {
            crate::storage_participant::control::reserve(connection, id, storage).await?;
        }
    }
    sqlx::query("UPDATE openmis_control.operation SET participants_declared=true WHERE id=$1")
        .bind(id)
        .execute(connection)
        .await
        .map_err(|_| OperationError::Unavailable)?;
    Ok(())
}
fn valid_gid(gid: &str) -> bool {
    !gid.is_empty()
        && gid.len() < 200
        && gid
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b':' | b'-' | b'_'))
}

impl ControlStore {
    pub async fn participants(
        &self,
        id: &str,
        epoch: i64,
    ) -> Result<Vec<ParticipantRecord>, ParticipantError> {
        let mut connection = self
            .pool
            .acquire()
            .await
            .map_err(|_| ParticipantError::Unavailable)?;
        operation::resolution_owner(&mut connection, epoch, false).await?;
        let actual: Option<i64> =
            sqlx::query_scalar("SELECT owner_epoch FROM openmis_control.operation WHERE id=$1")
                .bind(id)
                .fetch_optional(&mut *connection)
                .await
                .map_err(|_| ParticipantError::Unavailable)?;
        if actual != Some(epoch) {
            return Err(ParticipantError::StaleOwner);
        }
        sqlx::query(
            "SELECT * FROM openmis_control.participant WHERE operation_id=$1 ORDER BY resource",
        )
        .bind(id)
        .fetch_all(&mut *connection)
        .await
        .map_err(|_| ParticipantError::Unavailable)?
        .into_iter()
        .map(decode)
        .collect()
    }
    async fn start_participant(&self, ticket: &ParticipantRecord) -> Result<(), ParticipantError> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|_| ParticipantError::Unavailable)?;
        lock_operation(
            &mut tx,
            &ticket.operation_id,
            ticket.generation_epoch,
            false,
        )
        .await?;
        let op = operation::load(&mut tx, &ticket.operation_id)
            .await?
            .ok_or(ParticipantError::Conflict)?;
        if op.decision.is_some()
            || !matches!(
                op.state,
                OperationState::Accepted | OperationState::Preparing
            )
        {
            return Err(ParticipantError::Conflict);
        }
        let changed=sqlx::query("UPDATE openmis_control.participant SET state='preparing' WHERE operation_id=$1 AND resource=$2 AND transaction_id=$3 AND state='declared'").bind(&ticket.operation_id).bind(&ticket.resource).bind(&ticket.transaction_id).execute(&mut *tx).await.map_err(|_|ParticipantError::Unavailable)?;
        if changed.rows_affected() != 1 {
            return Err(ParticipantError::Conflict);
        }
        if op.state == OperationState::Accepted {
            sqlx::query("UPDATE openmis_control.operation SET state='preparing',revision=revision+1,updated_at=clock_timestamp() WHERE id=$1").bind(&ticket.operation_id).execute(&mut *tx).await.map_err(|_|ParticipantError::Unavailable)?;
        }
        tx.commit().await.map_err(|_| ParticipantError::Unavailable)
    }
    async fn attach_native_xid(
        &self,
        ticket: &ParticipantRecord,
        xid: &str,
    ) -> Result<(), ParticipantError> {
        xid.parse::<u64>().map_err(|_| ParticipantError::Invalid)?;
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|_| ParticipantError::Unavailable)?;
        lock_operation(
            &mut tx,
            &ticket.operation_id,
            ticket.generation_epoch,
            false,
        )
        .await?;
        let result=sqlx::query("UPDATE openmis_control.participant SET full_xid=$3 WHERE operation_id=$1 AND resource=$2 AND state='preparing' AND full_xid IS NULL").bind(&ticket.operation_id).bind(&ticket.resource).bind(xid).execute(&mut *tx).await.map_err(|_|ParticipantError::Unavailable)?;
        if result.rows_affected() != 1 {
            return Err(ParticipantError::Conflict);
        }
        tx.commit().await.map_err(|_| ParticipantError::Unavailable)
    }
    async fn before_native_prepare(
        &self,
        ticket: &ParticipantRecord,
    ) -> Result<(), ParticipantError> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|_| ParticipantError::Unavailable)?;
        lock_operation(
            &mut tx,
            &ticket.operation_id,
            ticket.generation_epoch,
            false,
        )
        .await?;
        let op = operation::load(&mut tx, &ticket.operation_id)
            .await?
            .ok_or(ParticipantError::Conflict)?;
        let actual = record(&mut tx, &ticket.operation_id, &ticket.resource).await?;
        if op.decision.is_some()
            || actual.state != ParticipantState::Preparing
            || actual.full_xid != ticket.full_xid
        {
            return Err(ParticipantError::Conflict);
        }
        tx.commit().await.map_err(|_| ParticipantError::Unavailable)
    }
    pub(crate) async fn note_prepared(
        &self,
        ticket: &ParticipantRecord,
        observation: &str,
    ) -> Result<(), ParticipantError> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|_| ParticipantError::Unavailable)?;
        lock_operation(
            &mut tx,
            &ticket.operation_id,
            ticket.generation_epoch,
            false,
        )
        .await?;
        let updated=sqlx::query("UPDATE openmis_control.participant SET state='prepared',prepared_at=coalesce(prepared_at,clock_timestamp()),observation=$4 WHERE operation_id=$1 AND resource=$2 AND full_xid IS NOT DISTINCT FROM $3 AND state IN ('preparing','prepared')").bind(&ticket.operation_id).bind(&ticket.resource).bind(&ticket.full_xid).bind(observation).execute(&mut *tx).await.map_err(|_|ParticipantError::Unavailable)?;
        if updated.rows_affected() != 1 {
            return Err(ParticipantError::Conflict);
        }
        sqlx::query("UPDATE openmis_control.operation SET state='prepared',revision=revision+1,updated_at=clock_timestamp() WHERE id=$1 AND state='preparing' AND decision IS NULL AND NOT EXISTS(SELECT 1 FROM openmis_control.participant WHERE operation_id=$1 AND state<>'prepared')").bind(&ticket.operation_id).execute(&mut *tx).await.map_err(|_|ParticipantError::Unavailable)?;
        tx.commit().await.map_err(|_| ParticipantError::Unavailable)
    }
    pub(crate) async fn resolution_record(
        &self,
        permit: &DecisionPermit,
        ticket: &ParticipantRecord,
    ) -> Result<ParticipantRecord, ParticipantError> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|_| ParticipantError::Unavailable)?;
        lock_operation(&mut tx, &ticket.operation_id, permit.epoch, true).await?;
        let decided: Option<String> = sqlx::query_scalar(
            "SELECT outcome FROM openmis_control.decision WHERE operation_id=$1",
        )
        .bind(&ticket.operation_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|_| ParticipantError::Unavailable)?;
        if permit.operation_id != ticket.operation_id
            || decided.as_deref() != Some(permit.outcome.as_str())
        {
            return Err(ParticipantError::Conflict);
        }
        let actual = record(&mut tx, &ticket.operation_id, &ticket.resource).await?;
        if actual.transaction_id != ticket.transaction_id {
            return Err(ParticipantError::Conflict);
        }
        tx.commit()
            .await
            .map_err(|_| ParticipantError::Unavailable)?;
        Ok(actual)
    }
    pub(crate) async fn note_resolved(
        &self,
        permit: &DecisionPermit,
        ticket: &ParticipantRecord,
        observation: &str,
    ) -> Result<(), ParticipantError> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|_| ParticipantError::Unavailable)?;
        lock_operation(&mut tx, &ticket.operation_id, permit.epoch, true).await?;
        let actual = record(&mut tx, &ticket.operation_id, &ticket.resource).await?;
        let state = match permit.outcome {
            Outcome::Commit => "committed",
            Outcome::Abort => "aborted",
        };
        if matches!(
            actual.state,
            ParticipantState::Committed | ParticipantState::Aborted
        ) {
            let same = matches!(
                (actual.state, permit.outcome),
                (ParticipantState::Committed, Outcome::Commit)
                    | (ParticipantState::Aborted, Outcome::Abort)
            );
            return if same {
                Ok(())
            } else {
                Err(ParticipantError::IntegrityIncident)
            };
        }
        sqlx::query("UPDATE openmis_control.participant SET state=$3,resolved_at=clock_timestamp(),observation=$4 WHERE operation_id=$1 AND resource=$2").bind(&ticket.operation_id).bind(&ticket.resource).bind(state).bind(observation).execute(&mut *tx).await.map_err(|_|ParticipantError::Unavailable)?;
        tx.commit().await.map_err(|_| ParticipantError::Unavailable)
    }
}
