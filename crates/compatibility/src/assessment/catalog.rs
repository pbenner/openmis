//! Bounded PostgreSQL catalog inspection. Every query runs in one read-only
//! repeatable snapshot; no migration, sequence allocation or native DML occurs.
use super::{AssessmentError, CatalogFingerprint, DatabaseObservation};
use serde_json::Value;
use sha2::{Digest, Sha256};
use sqlx::{PgConnection, PgPool, Row};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};

pub const CATEGORIES: &[&str] = &[
    "relations",
    "columns",
    "constraints",
    "triggers",
    "functions",
    "sequences",
    "indexes",
    "views",
    "types",
    "version_records",
    "rules",
    "namespaces",
    "extensions",
    "routines",
    "type_details",
    "relation_details",
    "index_details",
    "policies",
    "enum_values",
];
pub const QUERIES_JSON: &str = include_str!("catalog_queries.json");

#[derive(Debug, Clone)]
pub struct DatabaseBinding {
    pub database: String,
    pub system_identifier: String,
}
#[derive(Debug, Clone, Copy)]
pub struct CatalogLimits {
    pub max_rows: u32,
    pub max_bytes: usize,
    pub deadline: Duration,
}
pub struct CatalogReader {
    pool: PgPool,
    binding: DatabaseBinding,
    limits: CatalogLimits,
}
impl CatalogReader {
    pub fn new(
        pool: PgPool,
        binding: DatabaseBinding,
        limits: CatalogLimits,
    ) -> Result<Self, AssessmentError> {
        if binding.database.is_empty()
            || binding.database.len() > 63
            || binding.database.contains('\0')
            || binding.system_identifier.is_empty()
            || binding.system_identifier.len() > 128
            || !(1..=100_000).contains(&limits.max_rows)
            || !(1024..=67_108_864).contains(&limits.max_bytes)
            || limits.deadline.is_zero()
            || limits.deadline > Duration::from_secs(60)
        {
            return Err(AssessmentError::Invalid);
        }
        Ok(Self {
            pool,
            binding,
            limits,
        })
    }
    pub async fn inspect(&self) -> Result<DatabaseObservation, AssessmentError> {
        tokio::time::timeout(self.limits.deadline,async{
            let mut tx=self.pool.begin().await.map_err(|_|AssessmentError::Unavailable)?;
            sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY").execute(&mut *tx).await.map_err(|_|AssessmentError::Unavailable)?;
            sqlx::query("SET LOCAL search_path TO pg_catalog,public").execute(&mut *tx).await.map_err(|_|AssessmentError::Unavailable)?;
            sqlx::query("SELECT set_config('statement_timeout',$1,true)").bind(self.limits.deadline.as_millis().to_string()).execute(&mut *tx).await.map_err(|_|AssessmentError::Unavailable)?;
            let (database,cluster,postgresql_version):(String,String,String)=sqlx::query_as("SELECT current_database(),system_identifier::text,current_setting('server_version') FROM pg_control_system()").fetch_one(&mut *tx).await.map_err(|_|AssessmentError::Unavailable)?;
            let mut catalog=BTreeMap::new();
            let mut rows_by_category=BTreeMap::new();
            let mut total_bytes=0;
            let queries:BTreeMap<&str,&str>=serde_json::from_str(QUERIES_JSON).map_err(|_|AssessmentError::Invalid)?;
            for category in CATEGORIES {
                let query=queries.get(category).ok_or(AssessmentError::Invalid)?;
                if *category=="version_records" && !rows_by_category.get("relations").is_some_and(|rows:&Vec<Value>|rows.iter().any(|r|r["schema"]=="public"&&r["name"]=="database_version_logs")) {
                    catalog.insert((*category).into(),fingerprint(category,&[])?);
                    rows_by_category.insert(*category,vec![]);
                    continue;
                }
                let (rows,bytes)=read_rows(&mut tx,query,self.limits.max_rows,self.limits.max_bytes.saturating_sub(total_bytes)).await?;
                total_bytes+=bytes;
                catalog.insert((*category).into(),fingerprint(category,&rows)?);
                if matches!(*category,"relations"|"version_records"){rows_by_category.insert(*category,rows);}
            }
            let versions=&rows_by_category["version_records"];
            let revision=if versions.is_empty()||versions.iter().any(|r|r["run_status"]!="SUCCESS"||r["exception"]!=false){"unverified".to_owned()}else{versions.iter().filter_map(|r|r["db_version"].as_str()).max().unwrap_or("unverified").to_owned()};
            let mut residual_materials=BTreeSet::new();
            let required_behaviors=if rows_by_category["relations"].iter().any(|r|r["schema"]=="public"&&r["name"]=="data_all") {super::behaviors::inspect_in(&mut tx).await?}else{BTreeSet::new()};
            let registered_stores=if rows_by_category["relations"].iter().any(|r|r["schema"]=="public"&&r["name"]=="data_stores") {
                let rows:Vec<(String,String)>=sqlx::query_as("SELECT code,uuid FROM data_stores ORDER BY code LIMIT 257").fetch_all(&mut *tx).await.map_err(|_|AssessmentError::Unavailable)?;
                if rows.len()>256 || rows.iter().any(|(code,uuid)|code.len()>512||uuid.len()>512){return Err(AssessmentError::Capacity);}
                rows.into_iter().collect()
            }else{BTreeMap::new()};
            for row in &rows_by_category["relations"] {
                let Some(name)=row["name"].as_str() else{return Err(AssessmentError::Unavailable)};
                if row["schema"]=="public"&&matches!(row["kind"].as_str(),Some("r"|"p"))&&matches!(name,"materials"|"materials_all"|"material_properties"|"material_types"|"material_type_property_types") {
                    // Names are selected from this fixed set, never request SQL.
                    let present:bool=sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT EXISTS(SELECT 1 FROM public.{name})"))).fetch_one(&mut *tx).await.map_err(|_|AssessmentError::Unavailable)?;
                    if present{residual_materials.insert(format!("public.{name}"));}
                }
            }
            tx.commit().await.map_err(|_|AssessmentError::Unavailable)?;
            Ok(DatabaseObservation{configured_database:self.binding.database.clone(),observed_database:database,configured_cluster:self.binding.system_identifier.clone(),observed_cluster:cluster,postgresql_version,revision,catalog,residual_materials,required_behaviors,registered_stores})
        }).await.map_err(|_|AssessmentError::Unavailable)?
    }
}
async fn read_rows(
    c: &mut PgConnection,
    query: &str,
    max_rows: u32,
    max_bytes: usize,
) -> Result<(Vec<Value>, usize), AssessmentError> {
    let budget=sqlx::query(sqlx::AssertSqlSafe(format!("SELECT count(*)::bigint AS rows,coalesce(sum(octet_length(to_jsonb(c)::text)),0)::bigint AS bytes FROM ({query} LIMIT $1) c"))).bind(i64::from(max_rows)+1).fetch_one(&mut *c).await.map_err(|_|AssessmentError::Unavailable)?;
    let rows = budget.get::<i64, _>("rows");
    let bytes =
        usize::try_from(budget.get::<i64, _>("bytes")).map_err(|_| AssessmentError::Capacity)?;
    if rows > i64::from(max_rows) || bytes > max_bytes {
        return Err(AssessmentError::Capacity);
    }
    let values: Vec<Value> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT to_jsonb(c) FROM ({query} LIMIT $1) c"
    )))
    .bind(i64::from(max_rows) + 1)
    .fetch_all(c)
    .await
    .map_err(|_| AssessmentError::Unavailable)?;
    if values.len() as i64 != rows {
        return Err(AssessmentError::Unavailable);
    }
    Ok((values, bytes))
}
/// Mutable sequence positions and deployment role/database names are not schema
/// shape. Their operational identities and permissions are checked separately.
pub fn fingerprint(category: &str, rows: &[Value]) -> Result<CatalogFingerprint, AssessmentError> {
    if !CATEGORIES.contains(&category) || rows.len() > 100_000 {
        return Err(AssessmentError::Invalid);
    }
    let mut normalized = Vec::with_capacity(rows.len());
    for row in rows {
        let mut row = row.as_object().cloned().ok_or(AssessmentError::Invalid)?;
        if category == "sequences" {
            row.remove("last_value");
            row.remove("sequenceowner");
        }
        if category == "columns" {
            row.retain(|k, _| !k.ends_with("_catalog"));
        }
        if category == "triggers" && row.get("internal") == Some(&Value::Bool(true)) {
            let name = row
                .get("name")
                .and_then(Value::as_str)
                .ok_or(AssessmentError::Invalid)?
                .to_owned();
            if let Some((kind, number)) = name
                .strip_prefix("RI_ConstraintTrigger_")
                .and_then(|v| v.split_once('_'))
                && matches!(kind, "a" | "c")
                && !number.is_empty()
                && number.bytes().all(|c| c.is_ascii_digit())
            {
                let generated = format!("RI_ConstraintTrigger_{kind}_<generated>");
                let prefix = format!("CREATE CONSTRAINT TRIGGER \"{name}\" ");
                let definition = row
                    .get("definition")
                    .and_then(Value::as_str)
                    .ok_or(AssessmentError::Invalid)?;
                let tail = definition
                    .strip_prefix(&prefix)
                    .ok_or(AssessmentError::Invalid)?;
                row.insert(
                    "definition".into(),
                    Value::String(format!("CREATE CONSTRAINT TRIGGER \"{generated}\" {tail}")),
                );
                row.insert("name".into(), Value::String(generated));
            }
        }
        normalized.push(serde_json::to_string(&row).map_err(|_| AssessmentError::Invalid)?);
    }
    normalized.sort();
    let canonical = format!("[{}]", normalized.join(","));
    if canonical.len() > 67_108_864 {
        return Err(AssessmentError::Capacity);
    }
    Ok(CatalogFingerprint {
        rows: rows.len() as u64,
        sha256: format!("{:x}", Sha256::digest(canonical.as_bytes())),
    })
}
