//! Controlled native drift and reversible access grants for collaboration tests.
//! The operator supplies active fixture credentials; there is no HTTP exposure.
use super::settings::{Connection, Core};
use openmis_coordination::installation::{ActiveFamily, WriteMode};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgConnection;
use std::{
    fs,
    io::Write,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(super) enum Dimension {
    Properties,
    Placement,
    Relationships,
    Lifecycle,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Fault {
    ObserverGrant {
        space: String,
        restore: bool,
        backup: PathBuf,
    },
    CanonicalDrift {
        record: String,
        dimension: Dimension,
        destination: Option<String>,
    },
}

async fn stamp(c: &mut PgConnection, id: &str) -> Result<Value, String> {
    sqlx::query_scalar("SELECT jsonb_build_object('modification_timestamp',to_jsonb(s)->'modification_timestamp','version',to_jsonb(s)->'version') FROM samples_all s WHERE perm_id=$1")
        .bind(id).fetch_one(c).await.map_err(|_|"Native record stamp unavailable".into())
}

async fn drift(
    c: &mut PgConnection,
    epoch: i64,
    id: &str,
    dimension: &Dimension,
    destination: Option<&str>,
) -> Result<Value, String> {
    let owned: Option<i64> = sqlx::query_scalar("SELECT s.id FROM samples_all s JOIN spaces p ON p.id=s.space_id JOIN sample_types t ON t.id=s.saty_id WHERE s.perm_id=$1 AND p.code=$2 AND t.code='FORMS_SPECIMEN' AND s.del_id IS NULL FOR UPDATE OF s")
        .bind(id).bind(format!("FORMS_{epoch}")).fetch_optional(&mut *c).await.map_err(|_|"Canonical fixture target unavailable")?;
    let owner = owned.ok_or("Only a specimen in this generation's fixture space may be changed")?;
    let before = stamp(c, id).await?;
    let count = match dimension {
        Dimension::Properties => sqlx::query("UPDATE sample_properties p SET value='9007199254741001' FROM sample_type_property_types a JOIN property_types t ON t.id=a.prty_id WHERE p.samp_id=$1 AND p.stpt_id=a.id AND t.code='FORMS_SCORE'")
            .bind(owner).execute(&mut *c).await,
        Dimension::Placement => {
            let destination = destination.ok_or("Explicit fixture destination required")?;
            if destination != format!("COLLAB_DEST_{epoch}") {return Err("Unrelated fixture destination rejected".into());}
            sqlx::query("UPDATE samples_all SET space_id=(SELECT id FROM spaces WHERE code=$2) WHERE id=$1")
                .bind(owner).bind(destination).execute(&mut *c).await
        }
        Dimension::Relationships => sqlx::query("UPDATE sample_relationships_all SET parent_annotations=jsonb_build_object('collaboration','controlled native drift') WHERE sample_id_parent=$1 AND del_id IS NULL")
            .bind(owner).execute(&mut *c).await,
        Dimension::Lifecycle => sqlx::query("UPDATE samples_all SET frozen=true WHERE id=$1 AND NOT frozen")
            .bind(owner).execute(&mut *c).await,
    }.map_err(|_|"Native canonical fault failed")?.rows_affected();
    if count != 1 {
        return Err("Canonical fault requires exactly one fixture row".into());
    }
    let after = stamp(c, id).await?;
    if before != after {
        return Err("Canonical fault changed the superficial record stamp".into());
    }
    Ok(
        json!({"fixture_only":true,"dimension":dimension,"record_id":id,"scalar_stamp_before":before,"scalar_stamp_after":after,"changed_rows":count}),
    )
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Grant {
    epoch: i64,
    space: String,
    row: Value,
}

async fn grant(
    c: &mut PgConnection,
    epoch: i64,
    space: &str,
    restore: bool,
    backup: &Path,
) -> Result<Value, String> {
    if space != format!("FORMS_{epoch}") || !backup.is_absolute() {
        return Err("This generation's fixture space and an absolute backup are required".into());
    }
    if restore {
        let retained: Grant = serde_json::from_str(&crate::fencing::private_text(backup, 16384)?)
            .map_err(|_| "Invalid fixture grant backup")?;
        if retained.epoch != epoch || retained.space != space {
            return Err("Grant backup identity changed".into());
        }
        let count = sqlx::query("DELETE FROM role_assignments r WHERE to_jsonb(r)=$1 AND r.pers_id_grantee=(SELECT id FROM persons WHERE user_id='fixture_observer') AND r.space_id=(SELECT id FROM spaces WHERE code=$2) AND r.role_code='USER'")
            .bind(retained.row).bind(space).execute(c).await.map_err(|_|"Fixture grant restoration failed")?.rows_affected();
        if count != 1 {
            return Err("The fixture grant changed before restoration".into());
        }
        Ok(json!({"fixture_only":true,"fixture_grant_removed":true}))
    } else {
        let mut file = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(backup)
            .map_err(|_| "Fresh fixture grant backup required")?;
        let row: Value = sqlx::query_scalar("INSERT INTO role_assignments(id,role_code,space_id,pers_id_grantee,pers_id_registerer) SELECT nextval('role_assignment_id_seq'),'USER',s.id,o.id,a.id FROM spaces s,persons o,persons a WHERE s.code=$1 AND o.user_id='fixture_observer' AND a.user_id='fixture_admin' AND NOT EXISTS(SELECT 1 FROM role_assignments r WHERE r.space_id=s.id AND r.pers_id_grantee=o.id) RETURNING to_jsonb(role_assignments)")
            .bind(space).fetch_one(c).await.map_err(|_|"Fixture observer grant creation failed")?;
        let retained = Grant {
            epoch,
            space: space.into(),
            row,
        };
        file.write_all(&serde_json::to_vec(&retained).map_err(|_| "Cannot encode grant backup")?)
            .and_then(|()| file.sync_all())
            .map_err(|_| "Cannot persist grant backup")?;
        Ok(json!({"fixture_only":true,"fixture_grant_created":true}))
    }
}

pub(super) async fn run(
    core: &Core,
    connection: &Connection,
    fault: &Fault,
    base: &Path,
) -> Result<Value, String> {
    let store = core.store(base).await?;
    let installation = store
        .installation()
        .await
        .map_err(|_| "Fixture installation unavailable")?
        .ok_or("Fixture installation missing")?;
    if installation.active_family != ActiveFamily::Openmis
        || installation.mode != WriteMode::Enabled
        || !installation.admission_open
        || connection.role != format!("fixture_openmis_{}", core.epoch)
        || connection.database != core.native_read.database
    {
        return Err("The sole active native fixture writer is required".into());
    }
    let pool = connection.pool(base, false).await?;
    let mut tx = pool
        .begin()
        .await
        .map_err(|_| "Native fixture transaction unavailable")?;
    let result = match fault {
        Fault::ObserverGrant {
            space,
            restore,
            backup,
        } => grant(&mut tx, core.epoch, space, *restore, backup).await?,
        Fault::CanonicalDrift {
            record,
            dimension,
            destination,
        } => {
            drift(
                &mut tx,
                core.epoch,
                record,
                dimension,
                destination.as_deref(),
            )
            .await?
        }
    };
    tx.commit()
        .await
        .map_err(|_| "Native fixture fault commit failed")?;
    if let Fault::ObserverGrant {
        restore: true,
        backup,
        ..
    } = fault
    {
        fs::remove_file(backup).map_err(|_| "Cannot remove consumed fixture grant backup")?;
    }
    pool.close().await;
    Ok(result)
}
