//! The maintenance record outlives both application databases. A name is never recycled.
use super::{Binding, Failure, Result};
use sqlx::{Connection, PgConnection, Row};

pub(super) async fn lock(c: &mut PgConnection, control: &str, research: &str) -> Result<()> {
    sqlx::query("SET lock_timeout='10s'")
        .execute(&mut *c)
        .await?;
    let mut names = [control, research];
    names.sort_unstable();
    for name in names {
        sqlx::query(
            "SELECT pg_advisory_lock(hashtextextended('openmis/bootstrap/' || $1::text,0))",
        )
        .bind(name)
        .execute(&mut *c)
        .await?;
    }
    Ok(())
}
pub(super) async fn lookup(
    c: &mut PgConnection,
    control: &str,
    research: &str,
) -> Result<Option<(Binding, String)>> {
    let mut tx = c.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('openmis/bootstrap',0))")
        .execute(&mut *tx)
        .await?;
    let valid:Option<bool>=sqlx::query_scalar("SELECT n.nspowner=r.oid AND t.relowner=r.oid AND t.relkind='r'
 AND NOT t.relrowsecurity AND NOT t.relhasrules
 AND NOT EXISTS(SELECT FROM aclexplode(coalesce(n.nspacl,acldefault('n',n.nspowner))) WHERE grantee<>r.oid)
 AND NOT EXISTS(SELECT FROM aclexplode(coalesce(t.relacl,acldefault('r',t.relowner))) WHERE grantee<>r.oid)
 AND NOT EXISTS(SELECT FROM pg_proc WHERE pronamespace=n.oid)
 AND (SELECT array_agg(attname::text||':'||format_type(atttypid,atttypmod) ORDER BY attnum) FROM pg_attribute WHERE attrelid=t.oid AND attnum>0 AND NOT attisdropped AND attnotnull)=ARRAY['target:text','installation_id:text','binding:jsonb','phase:text','version:integer']
 AND (SELECT count(*) FROM pg_constraint WHERE conrelid=t.oid AND contype='c' AND convalidated)=2
 AND EXISTS(SELECT FROM pg_constraint WHERE conrelid=t.oid AND contype='p' AND conkey=ARRAY[1]::smallint[])
 AND NOT EXISTS(SELECT 1 FROM pg_class x WHERE x.relnamespace=n.oid AND x.relkind NOT IN ('i','t') AND x.oid<>t.oid) AND NOT EXISTS(SELECT FROM pg_trigger g WHERE g.tgrelid=t.oid AND NOT g.tgisinternal) FROM pg_namespace n JOIN pg_roles r ON r.rolname=current_user LEFT JOIN pg_class t ON t.relnamespace=n.oid AND t.relname='reservation' WHERE n.nspname='openmis_bootstrap'").fetch_optional(&mut *tx).await.map_err(|_|Failure("unexpected_store"))?;
    match valid {
        None => {
            tx.commit().await?;
            return Ok(None);
        }
        Some(false) => return Err(Failure("unexpected_store")),
        Some(true) => {}
    }
    let rows=sqlx::query("SELECT target,installation_id,binding,phase,version FROM openmis_bootstrap.reservation WHERE target IN ($1,$2) ORDER BY target").bind(control).bind(research).fetch_all(&mut *tx).await?;
    tx.commit().await?;
    if rows.is_empty() {
        return Ok(None);
    }
    if rows.len() != 2 {
        return Err(Failure("reservation_conflict"));
    }
    let b: Binding = serde_json::from_value(rows[0].try_get("binding")?)
        .map_err(|_| Failure("unexpected_store"))?;
    let phase: String = rows[0].try_get("phase")?;
    if b.control != control || b.research != research || b.installation_id.is_empty() {
        return Err(Failure("reservation_conflict"));
    }
    for r in rows {
        if r.try_get::<i32, _>("version")? != 1
            || r.try_get::<&str, _>("phase")? != phase
            || r.try_get::<&str, _>("installation_id")? != b.installation_id
            || r.try_get::<serde_json::Value, _>("binding")? != serde_json::json!(b)
        {
            return Err(Failure("reservation_conflict"));
        }
    }
    Ok(Some((b, phase)))
}

pub(super) async fn reserve(c: &mut PgConnection, b: &Binding) -> Result<()> {
    let mut tx = c.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('openmis/bootstrap',0))")
        .execute(&mut *tx)
        .await?;
    let missing: bool = sqlx::query_scalar("SELECT to_regnamespace('openmis_bootstrap') IS NULL")
        .fetch_one(&mut *tx)
        .await?;
    if missing {
        sqlx::raw_sql("CREATE SCHEMA openmis_bootstrap;
 REVOKE ALL ON SCHEMA openmis_bootstrap FROM PUBLIC;
 CREATE TABLE openmis_bootstrap.reservation(
 target text PRIMARY KEY,installation_id text NOT NULL,binding jsonb NOT NULL,
 phase text NOT NULL CHECK(phase IN ('reserved','creating_control','control_bound','creating_research','pair_bound','sealed')),
 version int NOT NULL CHECK(version=1));
 REVOKE ALL ON openmis_bootstrap.reservation FROM PUBLIC;").execute(&mut *tx).await?;
    }
    sqlx::query("INSERT INTO openmis_bootstrap.reservation(target,installation_id,binding,phase,version) VALUES ($1,$3,$4,'reserved',1),($2,$3,$4,'reserved',1)").bind(&b.control).bind(&b.research).bind(&b.installation_id).bind(serde_json::json!(b)).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}
pub(super) async fn advance(c: &mut PgConnection, b: &Binding, old: &str, new: &str) -> Result<()> {
    let mut tx = c.begin().await?;
    let result=sqlx::query("UPDATE openmis_bootstrap.reservation SET phase=$1 WHERE target IN ($2,$3) AND binding=$4 AND phase=$5 AND installation_id=$6").bind(new).bind(&b.control).bind(&b.research).bind(serde_json::json!(b)).bind(old).bind(&b.installation_id).execute(&mut *tx).await?;
    if result.rows_affected() != 2 {
        return Err(Failure("reservation_conflict"));
    }
    tx.commit().await?;
    Ok(())
}
