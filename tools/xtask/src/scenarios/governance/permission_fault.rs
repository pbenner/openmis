//! Controlled permission revocation in the active fixture writer container.
//! This is fault injection, not the product's grant-management implementation.
use super::settings::{Action, Settings};
use serde_json::Value;
use std::{fs, io::Write, os::unix::fs::OpenOptionsExt, path::Path};

pub(super) async fn run(settings: &Settings, base: &Path) -> Result<(), String> {
    let Action::PermissionFault {
        connection,
        restore,
    } = &settings.action
    else {
        return Err("Permission fault settings required".into());
    };
    let _store = settings.core.store(base).await?;
    if connection.database != settings.core.native_read.database
        || connection.role != format!("fixture_openmis_{}", settings.core.epoch)
    {
        return Err("Active isolated generation writer required".into());
    }
    let path = Path::new("/dev/shm/governance-admin-grants.json");
    let pool = connection.pool(base, false).await?;
    let mut tx = pool
        .begin()
        .await
        .map_err(|_| "Permission fixture transaction unavailable")?;
    if *restore {
        let text = crate::fencing::private_text(path, 16_384)?;
        let rows: Vec<Value> =
            serde_json::from_str(&text).map_err(|_| "Invalid permission fixture backup")?;
        if rows.len() != 1 {
            return Err("Expected one isolated administrator grant".into());
        }
        let n = sqlx::query("INSERT INTO role_assignments SELECT r.* FROM jsonb_populate_recordset(NULL::role_assignments,$1) r WHERE r.pers_id_grantee=(SELECT id FROM persons WHERE user_id='fixture_admin') AND r.role_code='ADMIN' AND r.space_id IS NULL AND r.project_id IS NULL")
            .bind(serde_json::to_value(rows).map_err(|_| "Cannot decode permission backup")?).execute(&mut *tx).await.map_err(|_| "Permission fixture restoration failed")?.rows_affected();
        if n != 1 {
            return Err("Permission fixture restoration identity mismatch".into());
        }
        tx.commit()
            .await
            .map_err(|_| "Permission restoration commit failed")?;
        fs::remove_file(path).map_err(|_| "Cannot remove consumed private fixture backup")?;
    } else {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)
            .map_err(|_| "A permission fault is already outstanding")?;
        let rows: Vec<Value> = sqlx::query_scalar("DELETE FROM role_assignments a USING persons p WHERE a.pers_id_grantee=p.id AND p.user_id='fixture_admin' AND a.role_code='ADMIN' AND a.space_id IS NULL AND a.project_id IS NULL RETURNING to_jsonb(a)")
            .fetch_all(&mut *tx).await.map_err(|_| "Permission fixture revocation failed")?;
        if rows.len() != 1 {
            return Err("Expected exactly one isolated administrator grant".into());
        }
        file.write_all(&serde_json::to_vec(&rows).map_err(|_| "Cannot encode permission backup")?)
            .and_then(|()| file.sync_all())
            .map_err(|_| "Cannot persist permission restoration data")?;
        tx.commit()
            .await
            .map_err(|_| "Permission fault commit failed")?;
    }
    pool.close().await;
    println!(
        "{}",
        serde_json::json!({"fixture_only":true,"permission_fault_restored":restore})
    );
    Ok(())
}
