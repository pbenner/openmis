//! Reversible canonical drift in the sole active native fixture generation.
//! No product endpoint exposes this operator-only acceptance capability.
use super::settings::{Action, Settings};
use openmis_coordination::installation::{ActiveFamily, WriteMode};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::PgConnection;
use std::{fs, io::Write, os::unix::fs::OpenOptionsExt, path::Path};

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Kind {
    PropertyDatatype { property_code: String },
    WorkspaceAccess { writable_space: String },
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Backup {
    epoch: i64,
    fault: Kind,
    before: Value,
    injected: Value,
}
fn key(value: &Value, name: &str) -> Result<i64, String> {
    value[name]
        .as_i64()
        .filter(|n| *n > 0)
        .ok_or_else(|| "Native fixture row identity missing".into())
}
async fn observe(c: &mut PgConnection, fault: &Kind) -> Result<Value, String> {
    match fault {
        Kind::PropertyDatatype { property_code } => {
            sqlx::query_scalar("SELECT to_jsonb(p) FROM property_types p WHERE code=$1 FOR UPDATE")
                .bind(property_code)
                .fetch_one(c)
                .await
        }
        Kind::WorkspaceAccess { .. } => {
            sqlx::query_scalar("SELECT to_jsonb(a) FROM role_assignments a WHERE a.pers_id_grantee=(SELECT id FROM persons WHERE user_id='fixture_admin') AND a.role_code='ADMIN' AND a.space_id IS NULL AND a.project_id IS NULL FOR UPDATE")
                .fetch_one(c)
                .await
        }
    }
    .map_err(|_| "Exact native guidance fixture row unavailable".into())
}
async fn inject(c: &mut PgConnection, fault: &Kind, before: &Value) -> Result<Value, String> {
    let id = key(before, "id")?;
    match fault {
        Kind::PropertyDatatype { .. } => {
            sqlx::query_scalar("UPDATE property_types p SET daty_id=(SELECT id FROM data_types WHERE code='REAL') WHERE p.id=$1 RETURNING to_jsonb(p)")
                .bind(id).fetch_one(c).await
        }
        Kind::WorkspaceAccess { writable_space } => {
            if !before["space_id"].is_null() {
                return Err("Fixture requires an existing instance administrator grant".into());
            }
            sqlx::query_scalar("UPDATE role_assignments a SET space_id=(SELECT id FROM spaces WHERE code=$2) WHERE a.id=$1 RETURNING to_jsonb(a)")
                .bind(id).bind(writable_space).fetch_one(c).await
        }
    }
    .map_err(|_| "Canonical guidance fault injection failed".into())
}
async fn restore(c: &mut PgConnection, retained: &Backup) -> Result<Value, String> {
    let id = key(&retained.before, "id")?;
    match &retained.fault {
        Kind::PropertyDatatype { .. } => {
            sqlx::query_scalar("UPDATE property_types p SET daty_id=$2 WHERE p.id=$1 AND to_jsonb(p)=$3 RETURNING to_jsonb(p)")
                .bind(id).bind(key(&retained.before, "daty_id")?).bind(&retained.injected)
                .fetch_one(c).await
        }
        Kind::WorkspaceAccess { .. } => {
            sqlx::query_scalar("UPDATE role_assignments a SET space_id=NULL WHERE a.id=$1 AND to_jsonb(a)=$2 RETURNING to_jsonb(a)")
                .bind(id).bind(&retained.injected).fetch_one(c).await
        }
    }
    .map_err(|_| "Canonical guidance restoration refused a changed row".into())
}

pub(super) async fn run(settings: &Settings, base: &Path) -> Result<(), String> {
    let Action::GuidanceFault {
        connection,
        fault,
        restore: restoring,
        backup,
    } = &settings.action
    else {
        return Err("Guidance fault settings required".into());
    };
    let store = settings.core.store(base).await?;
    let installation = store
        .installation()
        .await
        .map_err(|_| "Fixture installation unavailable")?
        .ok_or("Fixture installation missing")?;
    if installation.active_family != ActiveFamily::Openmis
        || installation.mode != WriteMode::Enabled
        || !installation.admission_open
        || connection.database != settings.core.native_read.database
        || connection.role != format!("fixture_openmis_{}", settings.core.epoch)
        || !backup.is_absolute()
    {
        return Err(
            "An active isolated native writer and explicit private backup are required".into(),
        );
    }
    let selected = match fault {
        Kind::PropertyDatatype { property_code } => property_code == "FILES_SCORE",
        Kind::WorkspaceAccess { writable_space } => {
            writable_space == &format!("FORMS_{}", settings.core.epoch)
        }
    };
    if !selected {
        return Err("Only this generation's original guidance fixture is supported".into());
    }
    let pool = connection.pool(base, false).await?;
    let mut tx = pool
        .begin()
        .await
        .map_err(|_| "Guidance fault transaction unavailable")?;
    if *restoring {
        let retained: Backup = serde_json::from_str(&crate::fencing::private_text(backup, 16_384)?)
            .map_err(|_| "Invalid private guidance restoration input")?;
        if retained.epoch != settings.core.epoch || retained.fault != *fault {
            return Err("Guidance fault generation or kind changed".into());
        }
        let restored = restore(&mut tx, &retained).await?;
        if restored != retained.before {
            return Err("Guidance restoration did not preserve the complete native row".into());
        }
        tx.commit()
            .await
            .map_err(|_| "Guidance restoration commit failed")?;
        fs::remove_file(backup).map_err(|_| "Cannot remove consumed guidance backup")?;
    } else {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(backup)
            .map_err(|_| "A guidance fault backup already exists or is inaccessible")?;
        let before = observe(&mut tx, fault).await?;
        let injected = inject(&mut tx, fault, &before).await?;
        if before == injected {
            return Err("The requested canonical fault did not change its fixture row".into());
        }
        if matches!(fault, Kind::WorkspaceAccess { .. }) {
            key(&injected, "space_id")?;
        }
        let retained = Backup {
            epoch: settings.core.epoch,
            fault: fault.clone(),
            before,
            injected,
        };
        file.write_all(
            &serde_json::to_vec(&retained).map_err(|_| "Cannot encode guidance restoration")?,
        )
        .and_then(|()| file.sync_all())
        .map_err(|_| "Cannot persist guidance restoration")?;
        tx.commit()
            .await
            .map_err(|_| "Guidance fault commit failed")?;
    }
    pool.close().await;
    store.close().await;
    println!(
        "{}",
        serde_json::json!({"fixture_only":true,"guidance_fault":fault,"restored":restoring})
    );
    Ok(())
}
