use super::{
    StorageError,
    manifest::{Binding, Change, Manifest, StorageAdmission},
};
use crate::{
    control::ControlStore,
    operation::{self, OperationError, OperationState, Outcome},
    participant::{self, ParticipantRecord, ParticipantState},
};
use serde_json::Value;
use sqlx::PgConnection;

/// Runs under the operation-intent transaction's installation row lock. Claims
/// stay held until coordinated publication, not merely one participant's resolve.
pub(crate) async fn reserve(
    connection: &mut PgConnection,
    id: &str,
    storage: &StorageAdmission,
) -> Result<(), OperationError> {
    let binding = serde_json::to_value(&storage.binding).map_err(|_| OperationError::Invalid)?;
    let known: Option<Value> = sqlx::query_scalar(
        "SELECT identity FROM openmis_control.storage_binding WHERE resource=$1",
    )
    .bind(&storage.binding.resource)
    .fetch_optional(&mut *connection)
    .await
    .map_err(|_| OperationError::Unavailable)?;
    if known.as_ref() != Some(&binding) || storage.manifest.binding != storage.binding {
        return Err(OperationError::Conflict);
    }
    let manifest = serde_json::to_value(&storage.manifest).map_err(|_| OperationError::Invalid)?;
    if serde_json::to_vec(&manifest)
        .map_err(|_| OperationError::Invalid)?
        .len()
        > 4_194_304
    {
        return Err(OperationError::Capacity);
    }
    sqlx::query("INSERT INTO openmis_control.storage_intent(operation_id,resource,manifest) VALUES($1,$2,$3)").bind(id).bind(&storage.binding.resource).bind(manifest).execute(&mut *connection).await.map_err(|_|OperationError::Unavailable)?;
    let (paths, exclusive): (Vec<_>, Vec<_>) = storage.manifest.claims().into_iter().unzip();
    let conflict:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM openmis_control.storage_claim c JOIN unnest($2::text[],$3::boolean[]) AS requested(path,exclusive) ON c.path=requested.path WHERE c.resource=$1 AND (c.exclusive OR requested.exclusive))").bind(&storage.binding.resource).bind(&paths).bind(&exclusive).fetch_one(&mut *connection).await.map_err(|_|OperationError::Unavailable)?;
    if conflict {
        return Err(OperationError::Conflict);
    }
    sqlx::query("INSERT INTO openmis_control.storage_claim(resource,path,operation_id,exclusive) SELECT $1,path,$4,exclusive FROM unnest($2::text[],$3::boolean[]) AS requested(path,exclusive)").bind(&storage.binding.resource).bind(paths).bind(exclusive).bind(id).execute(&mut *connection).await.map_err(|_|OperationError::Unavailable)?;
    let artifacts: Vec<_> = storage
        .manifest
        .changes
        .iter()
        .filter_map(|c| {
            if let Change::Put { artifact, .. } = c {
                Some(artifact.id.clone())
            } else {
                None
            }
        })
        .collect();
    let result=sqlx::query("INSERT INTO openmis_control.storage_stage_claim(resource,artifact,operation_id) SELECT $1,artifact,$3 FROM unnest($2::text[]) AS artifact ON CONFLICT DO NOTHING").bind(&storage.binding.resource).bind(&artifacts).bind(id).execute(&mut *connection).await.map_err(|_|OperationError::Unavailable)?;
    if result.rows_affected() != artifacts.len() as u64 {
        return Err(OperationError::Conflict);
    }
    Ok(())
}
impl ControlStore {
    pub(crate) async fn bind_storage(
        &self,
        binding: &Binding,
        epoch: i64,
    ) -> Result<(), StorageError> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|_| StorageError::Unavailable)?;
        operation::resolution_owner(&mut tx, epoch, true).await?;
        let identity = serde_json::to_value(binding).map_err(|_| StorageError::Invalid)?;
        let installation: String =
            sqlx::query_scalar("SELECT id FROM openmis_control.installation WHERE singleton")
                .fetch_one(&mut *tx)
                .await
                .map_err(|_| StorageError::Unavailable)?;
        if binding.installation != installation {
            return Err(StorageError::IntegrityIncident);
        }
        let known: Option<Value> = sqlx::query_scalar(
            "SELECT identity FROM openmis_control.storage_binding WHERE resource=$1",
        )
        .bind(&binding.resource)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|_| StorageError::Unavailable)?;
        if let Some(known) = known {
            if known != identity {
                return Err(StorageError::IntegrityIncident);
            }
        } else {
            operation::owner(&mut tx, epoch, false).await?;
            let inserted=sqlx::query("INSERT INTO openmis_control.storage_binding(resource,installation_id,identity) VALUES($1,$2,$3) ON CONFLICT DO NOTHING").bind(&binding.resource).bind(&binding.installation).bind(identity).execute(&mut *tx).await.map_err(|_|StorageError::Unavailable)?;
            if inserted.rows_affected() != 1 {
                return Err(StorageError::Conflict);
            }
        }
        tx.commit().await.map_err(|_| StorageError::Unavailable)
    }
    pub(crate) async fn storage_owner(
        &self,
        binding: &Binding,
        epoch: i64,
        resolving: bool,
    ) -> Result<(), StorageError> {
        let mut connection = self
            .pool
            .acquire()
            .await
            .map_err(|_| StorageError::Unavailable)?;
        if resolving {
            operation::resolution_owner(&mut connection, epoch, false).await?;
        } else {
            operation::owner(&mut connection, epoch, false).await?;
        }
        let actual:Option<Value>=sqlx::query_scalar("SELECT identity FROM openmis_control.storage_binding WHERE resource=$1 AND installation_id=$2").bind(&binding.resource).bind(&binding.installation).fetch_optional(&mut *connection).await.map_err(|_|StorageError::Unavailable)?;
        if actual != Some(serde_json::to_value(binding).map_err(|_| StorageError::Invalid)?) {
            return Err(StorageError::IntegrityIncident);
        }
        Ok(())
    }
    pub(crate) async fn storage_resolution_owner(
        &self,
        id: &str,
        epoch: i64,
        outcome: Outcome,
    ) -> Result<(), StorageError> {
        let mut connection = self
            .pool
            .acquire()
            .await
            .map_err(|_| StorageError::Unavailable)?;
        operation::resolution_owner(&mut connection, epoch, false).await?;
        let allowed:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM openmis_control.operation o JOIN openmis_control.decision d ON d.operation_id=o.id WHERE o.id=$1 AND o.owner_epoch=$2 AND d.outcome=$3)").bind(id).bind(epoch).bind(outcome.as_str()).fetch_one(&mut *connection).await.map_err(|_|StorageError::Unavailable)?;
        if allowed {
            Ok(())
        } else {
            Err(StorageError::StaleOwner)
        }
    }
    pub(crate) async fn storage_token(&self) -> Result<String, StorageError> {
        sqlx::query_scalar("SELECT gen_random_uuid()::text")
            .fetch_one(&self.pool)
            .await
            .map_err(|_| StorageError::Unavailable)
    }
    pub(crate) async fn storage_intent(
        &self,
        ticket: &ParticipantRecord,
    ) -> Result<Manifest, StorageError> {
        let manifest:Value=sqlx::query_scalar("SELECT manifest FROM openmis_control.storage_intent WHERE operation_id=$1 AND resource=$2").bind(&ticket.operation_id).bind(&ticket.resource).fetch_one(&self.pool).await.map_err(|_|StorageError::Unavailable)?;
        let manifest: Manifest =
            serde_json::from_value(manifest).map_err(|_| StorageError::IntegrityIncident)?;
        if !manifest.valid_format()
            || serde_json::to_value(&manifest.binding).ok() != ticket.storage_identity
        {
            return Err(StorageError::IntegrityIncident);
        }
        Ok(manifest)
    }
    pub(crate) async fn pending_storage_projection(
        &self,
        ticket: &ParticipantRecord,
    ) -> Result<Manifest, StorageError> {
        let mut connection = self
            .pool
            .acquire()
            .await
            .map_err(|_| StorageError::Unavailable)?;
        let op = operation::load(&mut connection, &ticket.operation_id)
            .await?
            .ok_or(StorageError::Conflict)?;
        let actual =
            participant::record(&mut connection, &ticket.operation_id, &ticket.resource).await?;
        if op.owner_epoch != ticket.generation_epoch
            || actual.generation_epoch != ticket.generation_epoch
            || actual.storage_identity != ticket.storage_identity
            || actual.kind != "storage"
            || op.decision.is_some()
            || !matches!(
                op.state,
                OperationState::Accepted | OperationState::Preparing | OperationState::Prepared
            )
        {
            return Err(StorageError::Conflict);
        }
        drop(connection);
        self.storage_intent(&actual).await
    }
    pub(crate) async fn start_storage_preparation(
        &self,
        ticket: &ParticipantRecord,
    ) -> Result<(), StorageError> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|_| StorageError::Unavailable)?;
        participant::lock_operation(
            &mut tx,
            &ticket.operation_id,
            ticket.generation_epoch,
            false,
        )
        .await?;
        let op = operation::load(&mut tx, &ticket.operation_id)
            .await?
            .ok_or(StorageError::Conflict)?;
        let actual = participant::record(&mut tx, &ticket.operation_id, &ticket.resource).await?;
        if op.decision.is_some()
            || !matches!(
                op.state,
                OperationState::Accepted | OperationState::Preparing | OperationState::Prepared
            )
            || actual.kind != "storage"
            || actual.storage_identity != ticket.storage_identity
            || actual.transaction_id != ticket.transaction_id
            || !matches!(
                actual.state,
                ParticipantState::Declared
                    | ParticipantState::Preparing
                    | ParticipantState::Prepared
            )
        {
            return Err(StorageError::Conflict);
        }
        sqlx::query("UPDATE openmis_control.participant SET state='preparing' WHERE operation_id=$1 AND resource=$2 AND state='declared'").bind(&ticket.operation_id).bind(&ticket.resource).execute(&mut *tx).await.map_err(|_|StorageError::Unavailable)?;
        sqlx::query("UPDATE openmis_control.operation SET state='preparing',revision=revision+1,updated_at=clock_timestamp() WHERE id=$1 AND state='accepted'").bind(&ticket.operation_id).execute(&mut *tx).await.map_err(|_|StorageError::Unavailable)?;
        tx.commit().await.map_err(|_| StorageError::Unavailable)
    }
}
