//! Durable ownership boundary. The session advisory lock serializes installation
//! controllers; only physical database/process proofs can advance the epoch.
use super::{
    DatabaseFenceProof, FenceError, GenerationProcessProof, RetiredContainer, WorkerKind,
    identifier,
};
use crate::control::ControlStore;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{Connection, Postgres, Row, pool::PoolConnection};
use std::{collections::BTreeSet, path::PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DatabaseTarget {
    pub resource: String,
    pub database: String,
    pub system_identifier: String,
    pub retired_roles: Vec<String>,
    pub recovery_role: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WorkerTarget {
    pub resource: String,
    pub container_id: String,
    pub kind: WorkerKind,
    pub writable_roots: Vec<PathBuf>,
    #[serde(default)]
    pub storage: Option<StorageFenceRoots>,
}
/// Explicit host paths corresponding to a broker's registered root identities.
/// They may be descendants of one mounted ancestor (needed for atomic renames).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct StorageFenceRoots {
    pub native: PathBuf,
    pub state: PathBuf,
    pub staging: PathBuf,
}
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FenceInventory {
    pub databases: Vec<DatabaseTarget>,
    pub workers: Vec<WorkerTarget>,
}
impl FenceInventory {
    pub(crate) fn validate(&self) -> Result<(), FenceError> {
        self.validate_profile(false)
    }
    fn validate_profile(&self, local: bool) -> Result<(), FenceError> {
        if self.databases.is_empty()
            || self.databases.len() > 256
            || (local && (!self.workers.is_empty() || self.databases.len() != 1))
            || self.workers.len() > 256
            || (!local && !self.workers.iter().any(|w| w.kind == WorkerKind::Storage))
        {
            return Err(FenceError::Incomplete);
        }
        let mut resources = BTreeSet::new();
        let mut databases = BTreeSet::new();
        let mut ids = BTreeSet::new();
        for db in &self.databases {
            if db.resource.is_empty()
                || db.resource.len() > 128
                || !resources.insert(&db.resource)
                || db.system_identifier.is_empty()
                || db.database.is_empty()
                || !databases.insert((&db.system_identifier, &db.database))
                || db.retired_roles.is_empty()
                || db.retired_roles.len() > 256
                || db.retired_roles.iter().any(|r| !identifier(r))
                || !identifier(&db.recovery_role)
                || db.retired_roles.contains(&db.recovery_role)
            {
                return Err(FenceError::Invalid);
            }
        }
        for worker in &self.workers {
            if worker.resource.is_empty()
                || worker.resource.len() > 128
                || !resources.insert(&worker.resource)
                || worker.container_id.len() != 64
                || !worker.container_id.bytes().all(|c| c.is_ascii_hexdigit())
                || !ids.insert(&worker.container_id)
                || (worker.kind == WorkerKind::Mutation && !worker.writable_roots.is_empty())
                || (worker.kind == WorkerKind::Storage && worker.writable_roots.is_empty())
                || worker.writable_roots.iter().any(|p| !p.is_absolute())
                || (worker.kind == WorkerKind::Mutation && worker.storage.is_some())
            {
                return Err(FenceError::Invalid);
            }
        }
        Ok(())
    }
}
pub(crate) async fn verify_storage_roots(
    connection: &mut sqlx::PgConnection,
    inventory: &FenceInventory,
) -> Result<(), FenceError> {
    use crate::storage_participant::{filesystem::identity_at, manifest::Binding};
    let bindings: Vec<Value> = sqlx::query_scalar(
        "SELECT identity FROM openmis_control.storage_binding ORDER BY resource",
    )
    .fetch_all(connection)
    .await
    .map_err(|_| FenceError::Unavailable)?;
    let inventory = inventory.clone();
    tokio::task::spawn_blocking(move || {
        let mut selected = Vec::new();
        for value in bindings {
            let binding: Binding =
                serde_json::from_value(value).map_err(|_| FenceError::WrongIdentity)?;
            let worker = inventory
                .workers
                .iter()
                .find(|w| w.resource == binding.resource && w.kind == WorkerKind::Storage)
                .ok_or(FenceError::Incomplete)?;
            let roots = worker.storage.as_ref().ok_or(FenceError::Incomplete)?;
            let allowed: Vec<_> = worker
                .writable_roots
                .iter()
                .map(|p| p.canonicalize().map_err(|_| FenceError::Unavailable))
                .collect::<Result<_, _>>()?;
            for (path, expected) in [
                (&roots.native, &binding.native),
                (&roots.state, &binding.state),
                (&roots.staging, &binding.staging),
            ] {
                if !path.is_absolute() {
                    return Err(FenceError::Invalid);
                }
                let path = path.canonicalize().map_err(|_| FenceError::Unavailable)?;
                if !allowed.iter().any(|root| path.starts_with(root)) {
                    return Err(FenceError::UnsafeIsolation);
                }
                if identity_at(&path).map_err(|_| FenceError::Unavailable)? != *expected {
                    return Err(FenceError::WrongIdentity);
                }
                if selected
                    .iter()
                    .any(|other: &PathBuf| path.starts_with(other) || other.starts_with(&path))
                {
                    return Err(FenceError::UnsafeIsolation);
                }
                selected.push(path);
            }
        }
        Ok(())
    })
    .await
    .map_err(|_| FenceError::Unavailable)?
}
pub struct FenceGuard {
    connection: PoolConnection<Postgres>,
    installation: String,
    old_epoch: i64,
    inventory: FenceInventory,
}
#[derive(Debug)]
pub struct RecoveryOwnership {
    installation: String,
    epoch: i64,
    inventory: FenceInventory,
}
impl RecoveryOwnership {
    pub fn installation(&self) -> &str {
        &self.installation
    }
    pub fn epoch(&self) -> i64 {
        self.epoch
    }
    pub fn inventory(&self) -> &FenceInventory {
        &self.inventory
    }
}
impl ControlStore {
    /// Restore a capability from completed physical evidence, never from an epoch
    /// assertion alone. Resolution stays in this recovery generation; no fresh
    /// mutation admission is enabled by restoring it.
    pub async fn recovery_ownership(&self, epoch: i64) -> Result<RecoveryOwnership, FenceError> {
        let mut connection = self
            .pool
            .acquire()
            .await
            .map_err(|_| FenceError::Unavailable)?;
        Self::recovery_ownership_in(&mut connection, epoch).await
    }
    pub(crate) async fn recovery_ownership_in(
        connection: &mut sqlx::PgConnection,
        epoch: i64,
    ) -> Result<RecoveryOwnership, FenceError> {
        let row=sqlx::query("SELECT i.id,f.inventory,coalesce(i.release_manifest->>'engine'='openmis-standalone/1' AND jsonb_typeof(f.evidence->'retired_processes')='array',false) AS local FROM openmis_control.writer_fence f JOIN openmis_control.installation i ON i.id=f.installation_id WHERE i.singleton AND i.active_family='openmis' AND i.mode='blocked' AND i.epoch=$1 AND f.new_epoch=i.epoch AND f.verified_at IS NOT NULL AND NOT EXISTS(SELECT 1 FROM openmis_control.writer_fence pending WHERE pending.installation_id=i.id AND pending.old_epoch=i.epoch AND pending.verified_at IS NULL)").bind(epoch).fetch_optional(connection).await.map_err(|_|FenceError::Unavailable)?.ok_or(FenceError::StaleOwner)?;
        let inventory: FenceInventory =
            serde_json::from_value(row.get("inventory")).map_err(|_| FenceError::WrongIdentity)?;
        inventory.validate_profile(row.get("local"))?;
        Ok(RecoveryOwnership {
            installation: row.get("id"),
            epoch,
            inventory,
        })
    }
    /// Operator-only composition boundary. The inventory must include the complete
    /// configured generation, not merely participants in one interrupted request.
    pub async fn begin_fence(
        &self,
        epoch: i64,
        inventory: FenceInventory,
    ) -> Result<FenceGuard, FenceError> {
        inventory.validate()?;
        self.start_fence(epoch, inventory, false).await
    }
    /// Database-only deployments keep an append-only inventory of every locally
    /// registered process. No caller-supplied PID or success flag is accepted.
    pub async fn begin_standalone_fence(
        &self,
        epoch: i64,
        database: DatabaseTarget,
    ) -> Result<FenceGuard, FenceError> {
        let inventory = FenceInventory {
            databases: vec![database],
            workers: vec![],
        };
        inventory.validate_profile(true)?;
        self.start_fence(epoch, inventory, true).await
    }
    async fn start_fence(
        &self,
        epoch: i64,
        inventory: FenceInventory,
        local: bool,
    ) -> Result<FenceGuard, FenceError> {
        if epoch <= 0 || epoch == i64::MAX {
            return Err(FenceError::Invalid);
        }
        let mut connection = self
            .pool
            .acquire()
            .await
            .map_err(|_| FenceError::Unavailable)?;
        // A session lock must never return to the general-purpose pool.
        connection.close_on_drop();
        let id: Option<String> =
            sqlx::query_scalar("SELECT id FROM openmis_control.installation WHERE singleton")
                .fetch_optional(&mut *connection)
                .await
                .map_err(|_| FenceError::Unavailable)?;
        let id = id.ok_or(FenceError::WrongIdentity)?;
        let acquired: bool = sqlx::query_scalar(
            "SELECT pg_try_advisory_lock(hashtextextended('openmis-fence:'||$1,0))",
        )
        .bind(&id)
        .fetch_one(&mut *connection)
        .await
        .map_err(|_| FenceError::Unavailable)?;
        if !acquired {
            return Err(FenceError::Busy);
        }
        let mut tx = connection
            .begin()
            .await
            .map_err(|_| FenceError::Unavailable)?;
        let row=sqlx::query("SELECT active_family,epoch,release_manifest FROM openmis_control.installation WHERE singleton FOR UPDATE")
            .fetch_one(&mut *tx).await.map_err(|_|FenceError::Unavailable)?;
        if row.get::<String, _>("active_family") != "openmis" || row.get::<i64, _>("epoch") != epoch
        {
            return Err(FenceError::StaleOwner);
        }
        let manifest: Value = row.get("release_manifest");
        if local {
            if manifest["engine"] != "openmis-standalone/1" {
                return Err(FenceError::WrongIdentity);
            }
            let db = &inventory.databases[0];
            let matches:bool=sqlx::query_scalar("SELECT EXISTS(SELECT FROM openmis_control.standalone WHERE state='ready' AND binding->>'installation_id'=$1 AND binding->>'cluster'=$2 AND binding->>'research'=$3)
             AND NOT EXISTS(SELECT FROM openmis_control.storage_binding)
             AND EXISTS(SELECT FROM openmis_control.standalone_worker WHERE epoch=$4)
             AND NOT EXISTS(SELECT FROM openmis_control.standalone_worker WHERE epoch=$4 AND NOT (writer_role=ANY($5)))")
            .bind(&id).bind(&db.system_identifier).bind(&db.database).bind(epoch).bind(&db.retired_roles).fetch_one(&mut *tx).await.map_err(|_|FenceError::Unavailable)?;
            if !matches || db.resource != "research" || db.retired_roles.len() != 1 {
                return Err(FenceError::Incomplete);
            }
        }
        if let Some(expected) = manifest.get("database_versions").and_then(Value::as_object) {
            let names: BTreeSet<_> = inventory
                .databases
                .iter()
                .map(|d| d.database.as_str())
                .collect();
            if expected.keys().map(String::as_str).collect::<BTreeSet<_>>() != names {
                return Err(FenceError::Incomplete);
            }
        }
        let rows=sqlx::query("SELECT DISTINCT p.resource,p.kind,p.system_identifier,p.database_name,p.owner_role FROM openmis_control.participant p JOIN openmis_control.operation o ON o.id=p.operation_id WHERE o.state NOT IN ('completed','failed','cancelled')")
            .fetch_all(&mut *tx).await.map_err(|_|FenceError::Unavailable)?;
        for row in rows {
            let resource: String = row.get("resource");
            let covered = if row.get::<&str, _>("kind") == "postgresql" {
                inventory.databases.iter().any(|d| {
                    d.resource == resource
                        && Some(d.system_identifier.as_str())
                            == row.get::<Option<&str>, _>("system_identifier")
                        && Some(d.database.as_str()) == row.get::<Option<&str>, _>("database_name")
                        && row
                            .get::<Option<&str>, _>("owner_role")
                            .is_some_and(|r| d.retired_roles.iter().any(|owner| owner == r))
                })
            } else {
                inventory
                    .workers
                    .iter()
                    .any(|w| w.resource == resource && w.kind == WorkerKind::Storage)
            };
            if !covered {
                return Err(FenceError::Incomplete);
            }
        }
        verify_storage_roots(&mut tx, &inventory).await?;
        let encoded = serde_json::to_value(&inventory).map_err(|_| FenceError::Invalid)?;
        sqlx::query("INSERT INTO openmis_control.writer_fence(installation_id,old_epoch,inventory) VALUES($1,$2,$3) ON CONFLICT DO NOTHING")
            .bind(&id).bind(epoch).bind(&encoded).execute(&mut *tx).await.map_err(|_|FenceError::Unavailable)?;
        let existing:Value=sqlx::query_scalar("SELECT inventory FROM openmis_control.writer_fence WHERE installation_id=$1 AND old_epoch=$2 AND verified_at IS NULL")
            .bind(&id).bind(epoch).fetch_one(&mut *tx).await.map_err(|_|FenceError::StaleOwner)?;
        if existing != encoded {
            return Err(FenceError::WrongIdentity);
        }
        sqlx::query("UPDATE openmis_control.installation SET mode='blocked' WHERE singleton")
            .execute(&mut *tx)
            .await
            .map_err(|_| FenceError::Unavailable)?;
        // A failed physical fence still leaves pending work in recovery. This
        // changes its visible lifecycle only; ownership and decisions remain
        // untouched until every physical proof permits finish().
        sqlx::query("UPDATE openmis_control.operation SET state='recovering',revision=revision+1,updated_at=clock_timestamp() WHERE state NOT IN ('completed','failed','cancelled','recovering')")
            .execute(&mut *tx).await.map_err(|_| FenceError::Unavailable)?;
        tx.commit().await.map_err(|_| FenceError::Unavailable)?;
        Ok(FenceGuard {
            connection,
            installation: id,
            old_epoch: epoch,
            inventory,
        })
    }
}
impl FenceGuard {
    /// Abandon this attempt without clearing the durable write block.
    pub async fn release(self) -> Result<(), FenceError> {
        self.connection
            .close()
            .await
            .map_err(|_| FenceError::Unavailable)
    }
    pub fn inventory(&self) -> &FenceInventory {
        &self.inventory
    }
    /// Consumes proofs produced only by real physical drivers. No booleans,
    /// deserialized success reports, expired leases or epoch assertions substitute.
    pub async fn finish(
        mut self,
        databases: Vec<DatabaseFenceProof>,
        workers: Vec<RetiredContainer>,
        generation: GenerationProcessProof,
    ) -> Result<RecoveryOwnership, FenceError> {
        if self.inventory.workers.is_empty()
            || databases.len() != self.inventory.databases.len()
            || workers.len() != self.inventory.workers.len()
        {
            return Err(FenceError::Incomplete);
        }
        let mut seen = BTreeSet::new();
        for target in &self.inventory.databases {
            let proof = databases
                .iter()
                .find(|p| p.resource() == target.resource)
                .ok_or(FenceError::Incomplete)?;
            if !seen.insert(proof.resource())
                || proof.database() != target.database
                || proof.system_identifier() != target.system_identifier
                || proof.recovery_role() != target.recovery_role
                || proof.retired_roles() != target.retired_roles
            {
                return Err(FenceError::WrongIdentity);
            }
        }
        let mut seen = BTreeSet::new();
        for target in &self.inventory.workers {
            let proof = workers
                .iter()
                .find(|p| p.container_id() == target.container_id)
                .ok_or(FenceError::Incomplete)?;
            if !seen.insert(proof.container_id())
                || proof.installation() != self.installation
                || proof.epoch() != self.old_epoch
                || proof.kind() != target.kind
                || proof.writable_roots() != target.writable_roots
            {
                return Err(FenceError::WrongIdentity);
            }
        }
        generation
            .verify_retired(
                &self.installation,
                self.old_epoch,
                &self
                    .inventory
                    .workers
                    .iter()
                    .map(|w| w.container_id.clone())
                    .collect(),
            )
            .await?;
        verify_storage_roots(&mut self.connection, &self.inventory).await?;
        let evidence = json!({"databases":databases.iter().map(|p|json!({"resource":p.resource(),"prepared":p.prepared_ids()})).collect::<Vec<_>>(),
            "retired_containers":workers.iter().map(|p|p.container_id()).collect::<Vec<_>>()});
        self.advance(evidence).await
    }
    /// Require both physical database exclusion and proof that every registered
    /// worker has disappeared from the same host and PID namespace.
    pub async fn finish_standalone(
        mut self,
        proof: DatabaseFenceProof,
    ) -> Result<RecoveryOwnership, FenceError> {
        let [target] = self.inventory.databases.as_slice() else {
            return Err(FenceError::Incomplete);
        };
        if !self.inventory.workers.is_empty()
            || proof.resource() != target.resource
            || proof.database() != target.database
            || proof.system_identifier() != target.system_identifier
            || proof.recovery_role() != target.recovery_role
            || proof.retired_roles() != target.retired_roles
        {
            return Err(FenceError::WrongIdentity);
        }
        let closed:bool=sqlx::query_scalar("SELECT pg_try_advisory_lock(hashtextextended('openmis/writer/'||$1::text,$2)) AND NOT EXISTS(SELECT FROM openmis_control.storage_binding)").bind(&self.installation).bind(self.old_epoch).fetch_one(&mut *self.connection).await.map_err(|_|FenceError::Unavailable)?;
        if !closed {
            return Err(FenceError::SessionsRemain);
        }
        let rows:Vec<(String,i64)>=sqlx::query_as("SELECT host,worker_pid FROM openmis_control.standalone_worker WHERE epoch=$1 ORDER BY registered_at").bind(self.old_epoch).fetch_all(&mut *self.connection).await.map_err(|_|FenceError::Unavailable)?;
        let host = local_host().ok_or(FenceError::UnsafeIsolation)?;
        if rows.is_empty() {
            return Err(FenceError::Incomplete);
        }
        for (identity, pid) in &rows {
            let path = PathBuf::from(format!("/proc/{pid}"));
            if identity != &host || path.try_exists().map_err(|_| FenceError::UnsafeIsolation)? {
                return Err(FenceError::UnsafeIsolation);
            }
        }
        self.advance(json!({"databases":[{"resource":proof.resource(),"prepared":proof.prepared_ids()}],"retired_processes":rows})).await
    }
    async fn advance(mut self, evidence: Value) -> Result<RecoveryOwnership, FenceError> {
        let mut tx = self
            .connection
            .begin()
            .await
            .map_err(|_| FenceError::Unavailable)?;
        let changed=sqlx::query("UPDATE openmis_control.installation SET epoch=epoch+1 WHERE id=$1 AND epoch=$2 AND active_family='openmis' AND mode='blocked'")
            .bind(&self.installation).bind(self.old_epoch).execute(&mut *tx).await.map_err(|_|FenceError::Unavailable)?;
        if changed.rows_affected() != 1 {
            return Err(FenceError::StaleOwner);
        }
        let changed=sqlx::query("UPDATE openmis_control.writer_fence SET new_epoch=$2+1,evidence=$3,verified_at=clock_timestamp() WHERE installation_id=$1 AND old_epoch=$2 AND verified_at IS NULL")
            .bind(&self.installation).bind(self.old_epoch).bind(evidence).execute(&mut *tx).await.map_err(|_|FenceError::Unavailable)?;
        if changed.rows_affected() != 1 {
            return Err(FenceError::StaleOwner);
        }
        sqlx::query("UPDATE openmis_control.operation SET owner_epoch=$1,state='recovering',revision=revision+1,updated_at=clock_timestamp() WHERE state NOT IN ('completed','failed','cancelled')")
            .bind(self.old_epoch+1).execute(&mut *tx).await.map_err(|_|FenceError::Unavailable)?;
        tx.commit().await.map_err(|_| FenceError::Unavailable)?;
        Ok(RecoveryOwnership {
            installation: self.installation,
            epoch: self.old_epoch + 1,
            inventory: self.inventory,
        })
    }
}

/// Bind Linux process observations to one boot, user and PID namespace.
pub(crate) fn local_host() -> Option<String> {
    use std::fs;
    let boot = fs::read_to_string("/proc/sys/kernel/random/boot_id").ok()?;
    let pid = fs::read_link("/proc/self/ns/pid").ok()?;
    let user = fs::read_link("/proc/self/ns/user").ok()?;
    let status = fs::read_to_string("/proc/self/status").ok()?;
    let uid = status.lines().find(|line| line.starts_with("Uid:"))?;
    let own = fs::read_link("/proc/self").ok()?;
    if own.to_str()? != std::process::id().to_string() {
        return None;
    }
    Some(format!(
        "{}/{}/{}/{}",
        boot.trim(),
        pid.display(),
        user.display(),
        uid
    ))
}
