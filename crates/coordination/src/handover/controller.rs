//! Local operator capability. Credentials and executable settings never appear
//! in public handover requests, notes, or persisted evidence.
use super::{Family, Handover, HandoverError, decode, settlement, unavailable, unsettled};
use crate::{
    control::ControlStore,
    fencing::{self, ContainerFenceSettings, DatabaseFenceSettings, FenceInventory, process},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::{Connection, Postgres, Row, pool::PoolConnection};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HandoverInventory {
    pub fence: FenceInventory,
    /// Explicit semantic participant names: main, messages and pathinfo.
    pub databases: BTreeMap<String, String>,
    pub drains: Vec<settlement::DrainPath>,
}
pub struct OperatorInputs {
    pub databases: Vec<DatabaseFenceSettings>,
    pub workers: Vec<ContainerFenceSettings>,
}
pub struct HandoverController {
    pub(super) connection: PoolConnection<Postgres>,
    pub(super) installation: String,
    pub(super) record: Handover,
    pub(super) inventory: HandoverInventory,
}
impl HandoverInventory {
    pub(super) fn validate(&self) -> Result<(), HandoverError> {
        self.fence.validate().map_err(|_| HandoverError::Invalid)?;
        if self
            .databases
            .keys()
            .map(String::as_str)
            .collect::<BTreeSet<_>>()
            != BTreeSet::from(["main", "messages", "pathinfo"])
            || self.databases.values().collect::<BTreeSet<_>>()
                != self.fence.databases.iter().map(|d| &d.resource).collect()
            || self.drains.is_empty()
            || self.drains.len() > 256
            || self.drains.iter().map(|d| d.kind).collect::<BTreeSet<_>>()
                != BTreeSet::from([
                    settlement::DrainKind::Journal,
                    settlement::DrainKind::Queue,
                    settlement::DrainKind::Transfer,
                ])
            || self
                .drains
                .iter()
                .map(|d| &d.resource)
                .collect::<BTreeSet<_>>()
                .len()
                != self.drains.len()
            || self.drains.iter().any(|d| {
                !super::token(&d.resource)
                    || !d.path.is_absolute()
                    || !self
                        .fence
                        .workers
                        .iter()
                        .any(|w| w.writable_roots.iter().any(|r| d.path.starts_with(r)))
            })
        {
            return Err(HandoverError::Incomplete);
        }
        Ok(())
    }
}
impl ControlStore {
    /// One local controller per installation, also serialized against same-family
    /// recovery fencing. Dropping this capability does not reopen admission.
    pub async fn handover_controller(
        &self,
        id: &str,
        revision: i64,
        inventory: HandoverInventory,
    ) -> Result<HandoverController, HandoverError> {
        inventory.validate()?;
        let mut connection = self.pool.acquire().await.map_err(unavailable)?;
        connection.close_on_drop();
        let installation: String =
            sqlx::query_scalar("SELECT id FROM openmis_control.installation WHERE singleton")
                .fetch_one(&mut *connection)
                .await
                .map_err(unavailable)?;
        let locked: bool = sqlx::query_scalar(
            "SELECT pg_try_advisory_lock(hashtextextended('openmis-fence:'||$1,0))",
        )
        .bind(&installation)
        .fetch_one(&mut *connection)
        .await
        .map_err(unavailable)?;
        if !locked {
            return Err(HandoverError::Busy);
        }
        let mut tx = connection.begin().await.map_err(unavailable)?;
        let current=sqlx::query("SELECT active_family,epoch,release_manifest FROM openmis_control.installation WHERE singleton FOR UPDATE").fetch_one(&mut *tx).await.map_err(unavailable)?;
        let row=sqlx::query("SELECT * FROM openmis_control.handover WHERE id=$1 AND revision=$2 AND completed_at IS NULL AND superseded_by IS NULL FOR UPDATE").bind(id).bind(revision).fetch_optional(&mut *tx).await.map_err(unavailable)?.ok_or(HandoverError::Conflict)?;
        let record = decode(&row)?;
        if record.old_epoch <= 0
            || record.old_epoch != current.get::<i64, _>("epoch")
            || record.source_family.as_str() != current.get::<&str, _>("active_family")
        {
            return Err(HandoverError::StaleOwner);
        }
        let manifest: Value = current.get("release_manifest");
        let expected = manifest
            .get("database_versions")
            .and_then(Value::as_object)
            .ok_or(HandoverError::Incomplete)?;
        if expected.keys().collect::<BTreeSet<_>>()
            != inventory
                .fence
                .databases
                .iter()
                .map(|d| &d.database)
                .collect()
        {
            return Err(HandoverError::WrongIdentity);
        }
        let encoded = serde_json::to_value(&inventory).map_err(|_| HandoverError::Invalid)?;
        if row
            .get::<Option<Value>, _>("inventory")
            .is_some_and(|known| known != encoded)
        {
            return Err(HandoverError::WrongIdentity);
        }
        if !unsettled(&mut tx).await?.is_empty() {
            return Err(HandoverError::Unsettled);
        }
        fencing::controller::verify_storage_roots(&mut tx, &inventory.fence)
            .await
            .map_err(|_| HandoverError::WrongIdentity)?;
        let row=sqlx::query("UPDATE openmis_control.handover SET inventory=$2,revision=revision+1,updated_at=clock_timestamp() WHERE id=$1 RETURNING *").bind(id).bind(encoded).fetch_one(&mut *tx).await.map_err(unavailable)?;
        // Existing work has settled; no worker may begin a new native effect.
        sqlx::query("UPDATE openmis_control.installation SET mode='blocked',admission_open=false WHERE singleton").execute(&mut *tx).await.map_err(unavailable)?;
        tx.commit().await.map_err(unavailable)?;
        Ok(HandoverController {
            connection,
            installation,
            record: decode(&row)?,
            inventory,
        })
    }
}
impl HandoverController {
    pub fn record(&self) -> &Handover {
        &self.record
    }
    pub async fn release(self) -> Result<(), HandoverError> {
        self.connection.close().await.map_err(unavailable)
    }
    fn inputs(&self, input: &OperatorInputs) -> Result<(), HandoverError> {
        if input.databases.len() != self.inventory.fence.databases.len()
            || input.workers.len() != self.inventory.fence.workers.len()
        {
            return Err(HandoverError::Incomplete);
        }
        for target in &self.inventory.fence.databases {
            let db = input
                .databases
                .iter()
                .find(|d| d.resource == target.resource)
                .ok_or(HandoverError::Incomplete)?;
            if db.database != target.database
                || db.system_identifier != target.system_identifier
                || db.retired_roles != target.retired_roles
                || db.recovery_role != target.recovery_role
            {
                return Err(HandoverError::WrongIdentity);
            }
        }
        for target in &self.inventory.fence.workers {
            let w = input
                .workers
                .iter()
                .find(|w| w.container_id == target.container_id)
                .ok_or(HandoverError::Incomplete)?;
            if w.installation != self.installation
                || w.epoch != self.record.old_epoch
                || w.kind != target.kind
                || w.writable_roots != target.writable_roots
            {
                return Err(HandoverError::WrongIdentity);
            }
        }
        Ok(())
    }
    pub(super) async fn persist(
        &mut self,
        state: &str,
        checks: Value,
        blockers: Value,
    ) -> Result<(), HandoverError> {
        let row=sqlx::query("UPDATE openmis_control.handover SET state=$3,verified_checks=$4,blocking_reasons=$5,revision=revision+1,updated_at=clock_timestamp() WHERE id=$1 AND revision=$2 AND completed_at IS NULL AND superseded_by IS NULL RETURNING *")
            .bind(&self.record.id).bind(self.record.revision).bind(state).bind(checks).bind(blockers).fetch_optional(&mut *self.connection).await.map_err(unavailable)?.ok_or(HandoverError::Conflict)?;
        self.record = decode(&row)?;
        Ok(())
    }
    /// Physical evidence is observed here. Durable preflight records support a
    /// restart after a kill/remove response is lost, with fresh absence checks.
    pub async fn retire(&mut self, input: &OperatorInputs) -> Result<(), HandoverError> {
        self.retire_inner(input, false).await
    }
    /// Deterministic interruption of a disposable operator fixture after worker
    /// removal. The persisted state remains blocked and carries no SQL fence.
    #[cfg(feature = "native-fixtures")]
    pub async fn retire_storage_fixture(
        &mut self,
        input: &OperatorInputs,
    ) -> Result<(), HandoverError> {
        self.retire_inner(input, true).await
    }
    async fn retire_inner(
        &mut self,
        input: &OperatorInputs,
        stop_after_storage: bool,
    ) -> Result<(), HandoverError> {
        self.inputs(input)?;
        let mut checks = self.record.verified_checks.clone();
        let first = input.workers.first().ok_or(HandoverError::Incomplete)?;
        let runtime = format!("{:x}", Sha256::digest(serde_json::to_vec(&input.workers.iter().map(|w| json!({"engine":w.engine,"environment":w.environment,"id":w.container_id,"readonly_files":w.readonly_files})).collect::<Vec<_>>()).map_err(|_|HandoverError::Invalid)?));
        if checks
            .get("runtime")
            .is_some_and(|known| known != &json!(runtime))
        {
            return Err(HandoverError::WrongIdentity);
        }
        checks["runtime"] = json!(runtime);
        let fields = checks.as_object_mut().ok_or(HandoverError::Invalid)?;
        fields.remove("settled");
        fields.remove("assessment");
        self.persist(
            "blocked",
            checks.clone(),
            json!(["Physical verification in progress"]),
        )
        .await?;

        process::verify_exclusive_roots(&input.workers)
            .await
            .map_err(|_| HandoverError::Incomplete)?;
        if checks.get("isolated_workers").is_none() {
            process::verify_remaining(
                first,
                &input
                    .workers
                    .iter()
                    .map(|w| w.container_id.clone())
                    .collect::<Vec<_>>(),
            )
            .await
            .map_err(|_| HandoverError::Incomplete)?;
            for w in &input.workers {
                process::inspect_isolated(w)
                    .await
                    .map_err(|_| HandoverError::Incomplete)?;
            }
            let identities = self
                .inventory
                .drains
                .iter()
                .map(|d| Ok((d.resource.clone(), settlement::path_identity(d)?)))
                .collect::<Result<BTreeMap<_, _>, HandoverError>>()?;
            checks["drain_roots"] = json!(identities);
            checks["isolated_workers"] = json!(
                input
                    .workers
                    .iter()
                    .map(|w| &w.container_id)
                    .collect::<Vec<_>>()
            );
            self.persist("blocked", checks.clone(), json!([])).await?;
        }
        let mut remaining = Vec::new();
        for w in &input.workers {
            if !process::absent(w)
                .await
                .map_err(|_| HandoverError::Unavailable)?
            {
                remaining.push(w.container_id.clone());
            }
        }
        process::verify_remaining(first, &remaining)
            .await
            .map_err(|_| HandoverError::Incomplete)?;
        for w in &input.workers {
            if remaining.contains(&w.container_id) {
                fencing::retire_container(w.clone())
                    .await
                    .map_err(|_| HandoverError::Incomplete)?;
            }
        }
        process::verify_remaining(first, &[])
            .await
            .map_err(|_| HandoverError::Incomplete)?;
        checks["retired_workers"] = checks["isolated_workers"].clone();
        self.persist("blocked", checks.clone(), json!([])).await?;
        if stop_after_storage {
            self.persist(
                "blocked",
                checks,
                json!(["Fixture interrupted after physical worker retirement"]),
            )
            .await?;
            return Err(HandoverError::Incomplete);
        }
        for db in &input.databases {
            // Re-fencing on every attempt makes old durable success insufficient.
            let proof = fencing::fence_database(db.clone())
                .await
                .map_err(|_| HandoverError::Incomplete)?;
            checks["database_fences"][&db.resource] = json!({"prepared":proof.prepared_ids()});
        }
        let state = if self.record.source_family == Family::Openbis {
            "legacy_fenced"
        } else {
            "openmis_fenced"
        };
        self.persist(state, checks, json!([])).await
    }
    pub async fn verify_settled(&mut self, input: &OperatorInputs) -> Result<(), HandoverError> {
        // Re-run all physical checks; a persisted checkpoint is not a new proof.
        self.retire(input).await?;
        let mut blockers = unsettled(&mut self.connection).await?;
        fencing::controller::verify_storage_roots(&mut self.connection, &self.inventory.fence)
            .await
            .map_err(|_| HandoverError::WrongIdentity)?;
        blockers.extend(
            super::storage_audit::inspect(&mut self.connection, &self.inventory.fence).await?,
        );
        for db in &input.databases {
            blockers.extend(
                settlement::database(db, self.inventory.databases["messages"] == db.resource)
                    .await?,
            );
        }
        blockers.extend(settlement::paths(
            &self.inventory.drains,
            &self.record.verified_checks["drain_roots"],
        )?);
        let checks = self.record.verified_checks.clone();
        if !blockers.is_empty() {
            self.persist(
                "blocked",
                checks,
                json!(
                    blockers
                        .iter()
                        .map(|b| format!("{}: {}", b.check, b.count))
                        .collect::<Vec<_>>()
                ),
            )
            .await?;
            return Err(HandoverError::Unsettled);
        }
        let mut checks = checks;
        checks["settled"] = json!(true);
        let state = if self.record.target_family == Family::Openmis {
            "openmis_verifying"
        } else {
            "legacy_verifying"
        };
        self.persist(state, checks, json!([])).await
    }
}
