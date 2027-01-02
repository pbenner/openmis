//! Persistent installation identity. No write-enabling transition exists without fencing.

use crate::control::{ControlError, ControlStore};
use serde_json::Value;
use sqlx::{Row, postgres::PgRow};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveFamily {
    Openbis,
    Openmis,
    None,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteMode {
    Enabled,
    ReadOnly,
    Blocked,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Installation {
    pub id: String,
    pub release_manifest: Value,
    pub active_family: ActiveFamily,
    pub epoch: i64,
    pub mode: WriteMode,
    pub admission_open: bool,
}

fn decode(row: PgRow) -> Result<Installation, ControlError> {
    Ok(Installation {
        id: row.get("id"),
        release_manifest: row.get("release_manifest"),
        epoch: row.get("epoch"),
        admission_open: row.get("admission_open"),
        active_family: match row.get::<&str, _>("active_family") {
            "openbis" => ActiveFamily::Openbis,
            "openmis" => ActiveFamily::Openmis,
            "none" => ActiveFamily::None,
            _ => return Err(ControlError::UnsupportedSchema),
        },
        mode: match row.get::<&str, _>("mode") {
            "enabled" => WriteMode::Enabled,
            "read_only" => WriteMode::ReadOnly,
            "blocked" => WriteMode::Blocked,
            _ => return Err(ControlError::UnsupportedSchema),
        },
    })
}

impl ControlStore {
    pub async fn installation(&self) -> Result<Option<Installation>, ControlError> {
        sqlx::query("SELECT id,release_manifest,active_family,epoch,mode,admission_open FROM openmis_control.installation WHERE singleton")
            .fetch_optional(&self.pool).await.map_err(|_| ControlError::DatabaseUnavailable)?.map(decode).transpose()
    }

    pub async fn register_installation(
        &self,
        id: &str,
        release_manifest: Value,
    ) -> Result<Installation, ControlError> {
        if id.is_empty() || id.chars().count() > 512 || !release_manifest.is_object() {
            return Err(ControlError::InvalidSettings);
        }
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|_| ControlError::DatabaseUnavailable)?;
        sqlx::query("INSERT INTO openmis_control.installation (id,release_manifest,active_family,epoch,mode) VALUES ($1,$2,'openbis',0,'read_only') ON CONFLICT (singleton) DO NOTHING")
            .bind(id).bind(&release_manifest).execute(&mut *tx).await.map_err(|_| ControlError::DatabaseUnavailable)?;
        let row = sqlx::query("SELECT id,release_manifest,active_family,epoch,mode,admission_open FROM openmis_control.installation WHERE singleton FOR UPDATE")
            .fetch_one(&mut *tx).await.map_err(|_| ControlError::DatabaseUnavailable)?;
        let installation = decode(row)?;
        if installation.id != id || installation.release_manifest != release_manifest {
            return Err(ControlError::Conflict);
        }
        tx.commit()
            .await
            .map_err(|_| ControlError::DatabaseUnavailable)?;
        Ok(installation)
    }
}

/// Only the owner of the newly created control store invokes this path.
pub(crate) async fn register_standalone(
    c: &mut sqlx::PgConnection,
    b: &crate::bootstrap::Binding,
) -> Result<(), sqlx::Error> {
    use sqlx::Connection;
    let mut tx = c.begin().await?;
    sqlx::raw_sql("CREATE TABLE openmis_control.standalone(
 singleton boolean PRIMARY KEY DEFAULT true CHECK(singleton), binding jsonb NOT NULL,
 kind text NOT NULL DEFAULT 'control' CHECK(kind='control'), version integer NOT NULL DEFAULT 1 CHECK(version>0),
 state text NOT NULL DEFAULT 'initializing' CHECK(state IN ('initializing','ready')));
 CREATE TABLE openmis_control.standalone_worker(
 epoch bigint NOT NULL, backend integer NOT NULL, worker_pid bigint NOT NULL CHECK(worker_pid>0),
 host text NOT NULL, writer_role name NOT NULL, budget integer NOT NULL CHECK(budget>0),
 registered_at timestamptz NOT NULL DEFAULT clock_timestamp(), PRIMARY KEY(epoch,backend,registered_at));").execute(&mut *tx).await?;
    sqlx::query("SELECT set_config('openmis.runtime_role',$1,true)")
        .bind(&b.runtime)
        .execute(&mut *tx)
        .await?;
    sqlx::raw_sql("DO $$ BEGIN EXECUTE format('REVOKE ALL ON openmis_control.standalone FROM %I',current_setting('openmis.runtime_role')); EXECUTE format('GRANT SELECT ON openmis_control.standalone TO %I',current_setting('openmis.runtime_role')); EXECUTE format('GRANT SELECT,INSERT ON openmis_control.standalone_worker TO %I',current_setting('openmis.runtime_role')); END $$;").execute(&mut *tx).await?;
    sqlx::query("INSERT INTO openmis_control.standalone(binding) VALUES ($1)")
        .bind(serde_json::json!(b))
        .execute(&mut *tx)
        .await?;
    let descriptor = standalone_descriptor(b);
    sqlx::query("INSERT INTO openmis_control.installation(id,release_manifest,active_family,epoch,mode,admission_open) VALUES($1,$2,'openmis',1,'read_only',false)").bind(&b.installation_id).bind(descriptor).execute(&mut *tx).await?;
    tx.commit().await
}

pub(crate) fn standalone_descriptor(b: &crate::bootstrap::Binding) -> Value {
    serde_json::json!({"engine":"openmis-standalone/1","database_versions":{(b.research.clone()):1}})
}

// A stale admission flag must never authorize a new job. PostgreSQL drops
// session advisory locks on disconnect, including an unclean worker exit.
pub(crate) async fn live_worker(
    c: &mut sqlx::PgConnection,
    epoch: i64,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("SELECT CASE WHEN release_manifest->>'engine'='openmis-standalone/1' THEN
  active_family='openmis' AND mode='enabled' AND admission_open AND epoch=$1
  AND NOT EXISTS(SELECT FROM openmis_control.writer_fence WHERE verified_at IS NULL)
  AND NOT EXISTS(SELECT FROM openmis_control.job j WHERE j.state IN ('running','recovering') AND (j.epoch<>i.epoch OR j.lease_until IS NULL OR j.lease_until<=clock_timestamp()))
  AND EXISTS(SELECT FROM pg_catalog.pg_locks l JOIN pg_catalog.pg_stat_activity a USING(pid)
   WHERE l.locktype='advisory' AND l.granted AND l.mode='ShareLock' AND l.objsubid=1
   AND l.database=(SELECT oid FROM pg_database WHERE datname=current_database())
   AND a.usename=current_user AND a.application_name='openmis-standalone-worker'
   AND ((l.classid::bigint << 32) | l.objid::bigint)=hashtextextended('openmis/writer/'||i.id,i.epoch))
  ELSE true END FROM openmis_control.installation i WHERE singleton").bind(epoch).fetch_one(c).await
}

impl ControlStore {
    pub async fn standalone_admission(&self, epoch: i64) -> Result<bool, ControlError> {
        let mut c = self
            .pool
            .acquire()
            .await
            .map_err(|_| ControlError::DatabaseUnavailable)?;
        live_worker(&mut c, epoch)
            .await
            .map_err(|_| ControlError::DatabaseUnavailable)
    }
    pub async fn enable_standalone(&self, expected: &Installation) -> Result<(), ControlError> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|_| ControlError::DatabaseUnavailable)?;
        let row=sqlx::query("SELECT id,release_manifest,active_family,epoch,mode,admission_open FROM openmis_control.installation WHERE singleton FOR UPDATE")
        .fetch_one(&mut *tx).await.map_err(|_|ControlError::DatabaseUnavailable)?;
        let current = decode(row)?;
        if current.id != expected.id
            || current.epoch != expected.epoch
            || current.release_manifest != expected.release_manifest
            || current.release_manifest["engine"] != "openmis-standalone/1"
            || current.active_family != ActiveFamily::Openmis
            || current.mode == WriteMode::Blocked
            || (current.mode == WriteMode::ReadOnly
                && (current.epoch != 1 || current.admission_open))
        {
            return Err(ControlError::Conflict);
        }
        let blocked:bool=sqlx::query_scalar("SELECT EXISTS(SELECT FROM openmis_control.writer_fence WHERE verified_at IS NULL)
        OR ($1>1 AND NOT EXISTS(SELECT FROM openmis_control.writer_fence WHERE verified_at IS NOT NULL AND new_epoch=$1))
        OR EXISTS(SELECT FROM openmis_control.job WHERE state IN ('running','recovering') AND (lease_until IS NULL OR lease_until<clock_timestamp() OR epoch<>$1))")
        .bind(current.epoch).fetch_one(&mut *tx).await.map_err(|_|ControlError::DatabaseUnavailable)?;
        if blocked {
            return Err(ControlError::Conflict);
        }
        if !live_worker(&mut tx, current.epoch)
            .await
            .map_err(|_| ControlError::DatabaseUnavailable)?
        {
            sqlx::query("UPDATE openmis_control.installation SET mode='enabled',admission_open=false WHERE singleton").execute(&mut *tx).await.map_err(|_|ControlError::DatabaseUnavailable)?;
        }
        tx.commit()
            .await
            .map_err(|_| ControlError::DatabaseUnavailable)
    }
    pub async fn register_worker(
        &self,
        expected: &Installation,
        config: &crate::control::DatabaseConfig,
        writer: &str,
        budget: u32,
    ) -> Result<sqlx::PgConnection, ControlError> {
        use sqlx::Connection;
        let mut c = sqlx::PgConnection::connect_with(
            &config
                .options
                .clone()
                .application_name("openmis-standalone-worker"),
        )
        .await
        .map_err(|_| ControlError::DatabaseUnavailable)?;
        let mut tx = c
            .begin()
            .await
            .map_err(|_| ControlError::DatabaseUnavailable)?;
        let updated=sqlx::query("UPDATE openmis_control.installation SET admission_open=true WHERE singleton AND id=$1 AND epoch=$2 AND mode='enabled' AND active_family='openmis' AND release_manifest=$3 AND release_manifest->>'engine'='openmis-standalone/1'
      AND NOT EXISTS(SELECT FROM openmis_control.writer_fence WHERE verified_at IS NULL)").bind(&expected.id).bind(expected.epoch).bind(&expected.release_manifest).execute(&mut *tx).await.map_err(|_|ControlError::DatabaseUnavailable)?;
        if updated.rows_affected() != 1 {
            return Err(ControlError::Conflict);
        }
        let host = crate::fencing::controller::local_host().unwrap_or_default();
        let registered=sqlx::query("INSERT INTO openmis_control.standalone_worker(epoch,backend,worker_pid,host,writer_role,budget)
        SELECT $1,pg_backend_pid(),$2,$3,$4,$5 WHERE NOT EXISTS(SELECT FROM openmis_control.standalone_worker WHERE epoch=$1 AND (writer_role<>$4 OR budget<>$5))")
        .bind(expected.epoch).bind(i64::from(std::process::id())).bind(host).bind(writer).bind(budget as i32).execute(&mut *tx).await.map_err(|_|ControlError::DatabaseUnavailable)?;
        if registered.rows_affected() != 1 {
            return Err(ControlError::Conflict);
        }
        sqlx::query(
            "SELECT pg_advisory_lock_shared(hashtextextended('openmis/writer/'||$1::text,$2))",
        )
        .bind(&expected.id)
        .bind(expected.epoch)
        .execute(&mut *tx)
        .await
        .map_err(|_| ControlError::DatabaseUnavailable)?;
        tx.commit()
            .await
            .map_err(|_| ControlError::DatabaseUnavailable)?;
        Ok(c)
    }
}
