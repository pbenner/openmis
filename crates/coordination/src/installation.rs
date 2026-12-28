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
