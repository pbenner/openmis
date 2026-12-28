//! Trusted auxiliary readers. Callers must authorize the canonical dataset and
//! hold its publication permit before exposing this metadata to a client.
use super::{StorageError, layout::relative};
use sqlx::{PgConnection, PgPool, Row};
use std::collections::{BTreeMap, BTreeSet};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuxiliaryKind {
    PathInfo,
    Messages,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuxiliaryIdentity {
    pub kind: AuxiliaryKind,
    pub database: String,
    pub system_identifier: String,
}
impl AuxiliaryIdentity {
    pub async fn verify_in(&self, c: &mut PgConnection) -> Result<(), StorageError> {
        let (database, system): (String, String) = sqlx::query_as(
            "SELECT current_database(),system_identifier::text FROM pg_control_system()",
        )
        .fetch_one(&mut *c)
        .await
        .map_err(|_| StorageError::Unavailable)?;
        if database != self.database || system != self.system_identifier {
            return Err(StorageError::IdentityMismatch);
        }
        let (version, success): (Option<String>, Option<bool>) = sqlx::query_as(
            "SELECT max(db_version),bool_and(run_status='SUCCESS') FROM database_version_logs",
        )
        .fetch_one(c)
        .await
        .map_err(|_| StorageError::Unavailable)?;
        let expected = match self.kind {
            AuxiliaryKind::PathInfo => "010",
            AuxiliaryKind::Messages => "001",
        };
        if version.as_deref() != Some(expected) || success != Some(true) {
            return Err(StorageError::Unsupported);
        }
        Ok(())
    }
}
#[derive(Clone)]
pub struct AuxiliaryCatalog {
    pool: PgPool,
    identity: AuxiliaryIdentity,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexedFile {
    pub native_id: i64,
    pub parent_id: Option<i64>,
    pub path: String,
    pub name: String,
    pub directory: bool,
    pub size: Option<u64>,
    pub crc32: Option<u32>,
    pub checksum: Option<String>,
    pub modified_unix_micros: Option<i64>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageInventory {
    pub total_messages: u64,
    /// A native column fact, not a proof of pending work: consumers also have
    /// individual cursors and message-type semantics that handover must verify.
    pub unconsumed_marker_count: u64,
    pub first_message: Option<i64>,
    pub last_message: Option<i64>,
    pub consumer_positions: BTreeMap<String, i64>,
}
impl AuxiliaryCatalog {
    pub async fn new(pool: PgPool, identity: AuxiliaryIdentity) -> Result<Self, StorageError> {
        if identity.database.is_empty()
            || identity.database.len() > 63
            || identity.database.contains('\0')
            || identity.system_identifier.is_empty()
            || identity.system_identifier.len() > 128
        {
            return Err(StorageError::InvalidConfiguration);
        }
        let mut c = pool
            .acquire()
            .await
            .map_err(|_| StorageError::Unavailable)?;
        identity.verify_in(&mut c).await?;
        drop(c);
        Ok(Self { pool, identity })
    }
    pub async fn files(
        &self,
        dataset: &str,
        location: &str,
        max_rows: u32,
        max_bytes: usize,
    ) -> Result<Vec<IndexedFile>, StorageError> {
        if self.identity.kind != AuxiliaryKind::PathInfo {
            return Err(StorageError::Unsupported);
        }
        if dataset.is_empty()
            || dataset.len() > 512
            || dataset.contains('\0')
            || !(1..=65536).contains(&max_rows)
            || max_bytes == 0
            || max_bytes > 67_108_864
        {
            return Err(StorageError::InvalidConfiguration);
        }
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|_| StorageError::Unavailable)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .execute(&mut *tx)
            .await
            .map_err(|_| StorageError::Unavailable)?;
        self.identity.verify_in(&mut tx).await?;
        let native: Option<(i64, String)> =
            sqlx::query_as("SELECT id,location FROM data_sets WHERE code=$1")
                .bind(dataset)
                .fetch_optional(&mut *tx)
                .await
                .map_err(|_| StorageError::Unavailable)?;
        let (key, stored) = native.ok_or(StorageError::NotFound)?;
        if stored != location {
            return Err(StorageError::IdentityMismatch);
        }
        let size:(i64,i64)=sqlx::query_as("SELECT count(*)::bigint,coalesce(sum(octet_length(to_jsonb(f)::text)),0)::bigint FROM (SELECT * FROM data_set_files WHERE dase_id=$1 ORDER BY id LIMIT $2) f").bind(key).bind(i64::from(max_rows)+1).fetch_one(&mut *tx).await.map_err(|_|StorageError::Unavailable)?;
        if size.0 > i64::from(max_rows) || size.1 > max_bytes as i64 {
            return Err(StorageError::Capacity);
        }
        let rows=sqlx::query("SELECT id,parent_id,relative_path,file_name,is_directory,size_in_bytes,checksum_crc32,checksum,(extract(epoch FROM last_modified)*1000000)::bigint AS modified FROM data_set_files WHERE dase_id=$1 ORDER BY id LIMIT $2").bind(key).bind(i64::from(max_rows)+1).fetch_all(&mut *tx).await.map_err(|_|StorageError::Unavailable)?;
        if rows.len() as i64 != size.0 {
            return Err(StorageError::Unavailable);
        }
        let mut result = Vec::new();
        for row in rows {
            let path: String = row.get("relative_path");
            relative(&path, true)?;
            let size = row
                .get::<Option<i64>, _>("size_in_bytes")
                .map(u64::try_from)
                .transpose()
                .map_err(|_| StorageError::Unsupported)?;
            result.push(IndexedFile {
                native_id: row.get("id"),
                parent_id: row.get("parent_id"),
                path,
                name: row.get("file_name"),
                directory: row.get("is_directory"),
                size,
                crc32: row
                    .get::<Option<i32>, _>("checksum_crc32")
                    .map(|x| x as u32),
                checksum: row.get("checksum"),
                modified_unix_micros: row.get("modified"),
            });
        }
        validate_tree(dataset, &result)?;
        tx.commit().await.map_err(|_| StorageError::Unavailable)?;
        Ok(result)
    }
    pub async fn messages(&self) -> Result<MessageInventory, StorageError> {
        if self.identity.kind != AuxiliaryKind::Messages {
            return Err(StorageError::Unsupported);
        }
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|_| StorageError::Unavailable)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .execute(&mut *tx)
            .await
            .map_err(|_| StorageError::Unavailable)?;
        self.identity.verify_in(&mut tx).await?;
        let (total,marked,first,last):(i64,i64,Option<i64>,Option<i64>)=sqlx::query_as("SELECT count(*)::bigint,count(*) FILTER(WHERE consumption_timestamp IS NULL)::bigint,min(id),max(id) FROM messages").fetch_one(&mut *tx).await.map_err(|_|StorageError::Unavailable)?;
        let budget:(i64,i64)=sqlx::query_as("SELECT count(*)::bigint,coalesce(sum(octet_length(consumer_id)),0)::bigint FROM (SELECT consumer_id FROM last_seen_messages LIMIT 4097) bounded").fetch_one(&mut *tx).await.map_err(|_|StorageError::Unavailable)?;
        if budget.0 > 4096 || budget.1 > 1_048_576 {
            return Err(StorageError::Capacity);
        }
        let rows:Vec<(String,i64)>=sqlx::query_as("SELECT consumer_id,last_seen_message_id FROM last_seen_messages ORDER BY consumer_id LIMIT 4097").fetch_all(&mut *tx).await.map_err(|_|StorageError::Unavailable)?;
        if rows.len() as i64 != budget.0 {
            return Err(StorageError::Unavailable);
        }
        tx.commit().await.map_err(|_| StorageError::Unavailable)?;
        Ok(MessageInventory {
            total_messages: total as u64,
            unconsumed_marker_count: marked as u64,
            first_message: first,
            last_message: last,
            consumer_positions: rows.into_iter().collect(),
        })
    }
}
fn validate_tree(dataset: &str, files: &[IndexedFile]) -> Result<(), StorageError> {
    let by_id: BTreeMap<_, _> = files.iter().map(|f| (f.native_id, f)).collect();
    let paths: BTreeSet<_> = files.iter().map(|f| &f.path).collect();
    if files.is_empty() || by_id.len() != files.len() || paths.len() != files.len() {
        return Err(StorageError::Unsupported);
    }
    for file in files {
        if file.native_id <= 0 {
            return Err(StorageError::Unsupported);
        }
        if file.path.is_empty() {
            if !file.directory || file.parent_id.is_some() || file.name != dataset {
                return Err(StorageError::Unsupported);
            }
        } else {
            let parent = file
                .parent_id
                .and_then(|id| by_id.get(&id))
                .ok_or(StorageError::Unsupported)?;
            let (prefix, name) = file
                .path
                .rsplit_once('/')
                .unwrap_or(("", file.path.as_str()));
            if !parent.directory || parent.path != prefix || file.name != name {
                return Err(StorageError::Unsupported);
            }
        }
    }
    if !paths.contains(&String::new()) {
        return Err(StorageError::Unsupported);
    }
    Ok(())
}
