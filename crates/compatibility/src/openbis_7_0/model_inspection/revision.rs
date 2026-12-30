use super::*;
use sha2::{Digest, Sha256};
/// All schema-213 definition tables participate, including native constraints
/// that are preserved rather than rewritten by a source model projection.
pub(super) const TABLES: &[&str] = &[
    "sample_types",
    "experiment_types",
    "data_set_types",
    "property_types",
    "sample_type_property_types",
    "experiment_type_property_types",
    "data_set_type_property_types",
    "controlled_vocabularies",
    "controlled_vocabulary_terms",
    "scripts",
    "data_types",
    "type_groups",
    "sample_type_type_groups",
    "semantic_annotations",
];
pub async fn revision_in(
    connection: &mut PgConnection,
    max_bytes: usize,
) -> Result<String, ReadError> {
    if !(1024..=64 * 1024 * 1024).contains(&max_bytes) {
        return Err(ReadError::Invalid);
    }
    sqlx::query("SET LOCAL TIME ZONE 'UTC'")
        .execute(&mut *connection)
        .await
        .map_err(|_| ReadError::Unavailable)?;
    let mut total = 0usize;
    let mut rows = 0i64;
    let mut hash = Sha256::new();
    for table in TABLES {
        let (n,bytes):(i64,i64)=sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT count(*),coalesce(sum(octet_length(row_to_json(t)::text)),0)::bigint FROM public.{table} t"))).fetch_one(&mut *connection).await.map_err(|_|ReadError::Unavailable)?;
        total = total
            .checked_add(usize::try_from(bytes).map_err(|_| ReadError::Unavailable)?)
            .ok_or(ReadError::Capacity)?;
        rows = rows.checked_add(n).ok_or(ReadError::Capacity)?;
        if total > max_bytes || rows > 131_072 {
            return Err(ReadError::Capacity);
        }
        let values:Vec<String>=sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT row_to_json(t)::text FROM public.{table} t ORDER BY to_jsonb(t)::text LIMIT 131073"))).fetch_all(&mut *connection).await.map_err(|_|ReadError::Unavailable)?;
        if i64::try_from(values.len()).ok() != Some(n) {
            return Err(ReadError::Unavailable);
        }
        hash.update((table.len() as u64).to_be_bytes());
        hash.update(table.as_bytes());
        for value in values {
            hash.update((value.len() as u64).to_be_bytes());
            hash.update(value.as_bytes());
        }
    }
    Ok(format!("native-model:{:x}", hash.finalize()))
}
