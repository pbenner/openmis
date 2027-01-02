//! Read-only inspection. A marker is valid only on its original cluster and database.
use super::{Failure, Result, connect};
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, Row, postgres::PgConnectOptions};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub installation_id: String,
    pub cluster: String,
    pub maintenance: String,
    pub research: String,
    pub control: String,
    pub research_owner: String,
    pub control_owner: String,
    pub reader: String,
    pub runtime: String,
}
#[derive(Debug, PartialEq, Eq)]
pub enum Store {
    Absent,
    Unmarked,
    Initializing(Binding),
    Ready(Binding),
}

pub(super) async fn cluster(c: &mut PgConnection) -> Result<String> {
    Ok(
        sqlx::query_scalar("SELECT system_identifier::text FROM pg_catalog.pg_control_system()")
            .fetch_one(c)
            .await?,
    )
}

pub async fn inspect(opts: &PgConnectOptions, control: bool) -> Result<Store> {
    let mut c = match connect(opts).await {
        Ok(c) => c,
        Err(Failure("database_missing")) => return Ok(Store::Absent),
        Err(e) => return Err(e),
    };
    let table = if control {
        "openmis_control.standalone"
    } else {
        "openmis_research.identity"
    };
    let owner:Option<String>=sqlx::query_scalar("SELECT pg_get_userbyid(d.datdba)::text FROM pg_catalog.pg_database d JOIN pg_catalog.pg_class t ON t.oid=to_regclass($1) AND t.relowner=d.datdba AND t.relkind='r' JOIN pg_catalog.pg_namespace n ON n.oid=t.relnamespace AND n.nspowner=d.datdba WHERE d.datname=current_database() AND current_database()=$2 AND session_user=$3 AND current_user=session_user").bind(table).bind(opts.get_database()).bind(opts.get_username()).fetch_optional(&mut c).await?;
    let Some(owner) = owner else {
        return Ok(Store::Unmarked);
    };
    let sql = if control {
        "SELECT binding,kind,version,state FROM openmis_control.standalone LIMIT 2"
    } else {
        "SELECT binding,kind,version,state FROM openmis_research.identity LIMIT 2"
    };
    let rows = sqlx::query(sql).fetch_all(&mut c).await?;
    let [row] = rows.as_slice() else {
        return Err(Failure("unexpected_store"));
    };
    let b: Binding =
        serde_json::from_value(row.try_get("binding")?).map_err(|_| Failure("unexpected_store"))?;
    let (kind, db, bound_owner) = if control {
        ("control", &b.control, &b.control_owner)
    } else {
        ("research", &b.research, &b.research_owner)
    };
    let names = [&b.control, &b.research, &b.maintenance];
    let roles = [&b.control_owner, &b.research_owner, &b.reader, &b.runtime];
    if names.iter().any(|n| n.is_empty())
        || names
            .into_iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len()
            != 3
        || roles.iter().any(|r| r.is_empty())
        || roles
            .into_iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len()
            != 4
        || b.installation_id.is_empty()
        || row.try_get::<&str, _>("kind")? != kind
        || Some(db.as_str()) != opts.get_database()
        || owner != *bound_owner
        || cluster(&mut c).await? != b.cluster
    {
        return Err(Failure("unexpected_store"));
    }
    if row.try_get::<i32, _>("version")? != 1 {
        return Err(Failure("unsupported_version"));
    }
    match row.try_get::<&str, _>("state")? {
        "initializing" => Ok(Store::Initializing(b)),
        "ready" => Ok(Store::Ready(b)),
        _ => Err(Failure("unexpected_store")),
    }
}
