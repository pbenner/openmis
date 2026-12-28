use super::*;
use openmis_compatibility::openbis_7_0::{
    receipts, relations::RelationReader, storage::DatasetCreatedNotification,
};
use openmis_contracts::{Wire, dto};
use openmis_coordination::{
    coordinator::{ResultVerifier, Verification},
    operation::Outcome,
};
use serde_json::{Value, json};

impl ResultVerifier for NativeServices {
    async fn verify(&self, v: &Verification<'_>) -> Result<(), CoordinatorError> {
        if !matches!(
            v.operation.operation_id.as_str(),
            "create_entity"
                | "update_entity"
                | "delete_entity"
                | "restore_entity"
                | "change_entity_lifecycle"
                | "create_relation"
                | "delete_relation"
        ) {
            return Err(CoordinatorError::Verification);
        }
        // The coordinator independently proves every participant rolled back.
        // Aborted operations have no result to compare or business SQL to replay.
        if v.outcome == Outcome::Abort {
            return Ok(());
        }
        let body = v.result_body.ok_or(CoordinatorError::Verification)?;
        dto::OperationResult::from_json(body).map_err(|_| CoordinatorError::Verification)?;
        let expected: Value =
            serde_json::from_str(body).map_err(|_| CoordinatorError::Verification)?;
        let value = &expected["value"];
        let field = |key: &str| value[key].as_str().ok_or(CoordinatorError::Verification);
        let barrier = self.publication.verification_barrier(v);
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|_| CoordinatorError::Unavailable)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .execute(&mut *tx)
            .await
            .map_err(|_| CoordinatorError::Unavailable)?;
        let actual = match expected["kind"].as_str() {
            Some("entity") => {
                let kind = commands::kind(field("kind")?).map_err(failure)?;
                let record = self
                    .reader(barrier)?
                    .transaction_record(&mut tx, &v.operation.principal, kind, field("id")?)
                    .await
                    .map_err(read_failure)?;
                let entity =
                    representation::entity(&record).map_err(|_| CoordinatorError::Verification)?;
                json!({"kind":"entity","value":entity})
            }
            Some("relation") => {
                let relation = RelationReader::new(
                    self.pool.clone(),
                    self.access.clone(),
                    barrier,
                    self.settings.reads,
                )
                .map_err(read_failure)?
                .transaction_relation(&mut tx, &v.operation.principal, field("id")?)
                .await
                .map_err(read_failure)?;
                let relation = representation::relation(&relation)
                    .map_err(|_| CoordinatorError::Verification)?;
                json!({"kind":"relation","value":relation})
            }
            Some("deletion") => {
                let kind = match field("target_type")? {
                    "relation" => None,
                    name => Some(commands::kind(name).map_err(failure)?),
                };
                if !receipts::deleted_in(
                    &mut tx,
                    kind,
                    field("target_id")?,
                    value["purged"]
                        .as_bool()
                        .ok_or(CoordinatorError::Verification)?,
                )
                .await
                .map_err(failure)?
                {
                    return Err(CoordinatorError::Verification);
                }
                expected.clone()
            }
            _ => return Err(CoordinatorError::Verification),
        };
        tx.commit()
            .await
            .map_err(|_| CoordinatorError::Unavailable)?;
        // The immutable receipt describes the mutation's original generation.
        // Recovery can advance the fencing epoch (or access publication version)
        // without changing the committed entity. Compare all native contents;
        // retain the original revision for replay instead of rewriting history.
        let contents = |mut value: Value| {
            if matches!(value["kind"].as_str(), Some("entity" | "relation"))
                && let Some(record) = value["value"].as_object_mut()
            {
                record.remove("revision");
            }
            value
        };
        if contents(actual) != contents(expected.clone()) {
            return Err(CoordinatorError::Verification);
        }
        let id = value["id"]
            .as_str()
            .or_else(|| value["target_id"].as_str())
            .ok_or(CoordinatorError::Verification)?;
        let identity = v.result_identity.ok_or(CoordinatorError::Verification)?;
        if identity["kind"] != expected["kind"]
            || identity["id"] != id
            || identity.get("revision") != value.get("revision")
        {
            return Err(CoordinatorError::Verification);
        }
        if v.operation.operation_id == "create_entity" && value["kind"] == "datasets" {
            let messages = self
                .settings
                .messages
                .as_ref()
                .ok_or(CoordinatorError::Verification)?;
            let id = v
                .operation
                .allocated_ids
                .iter()
                .find_map(|s| s.strip_prefix("native-message:"))
                .and_then(|s| s.parse().ok())
                .ok_or(CoordinatorError::Verification)?;
            let process = v
                .operation
                .allocated_ids
                .iter()
                .find_map(|s| s.strip_prefix("native-message-process:"))
                .ok_or(CoordinatorError::Verification)?;
            let mut connection = messages
                .pool
                .acquire()
                .await
                .map_err(|_| CoordinatorError::Unavailable)?;
            if !DatasetCreatedNotification::verify_in(
                &mut connection,
                &messages.identity,
                id,
                process,
                field("code")?,
                true,
            )
            .await
            .map_err(failure)?
            {
                return Err(CoordinatorError::Verification);
            }
        }
        Ok(())
    }
}
