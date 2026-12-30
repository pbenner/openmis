use super::*;
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcceptedChunk {
    pub chunk: openmis_domain::transfer::Chunk,
    pub sha256: String,
    pub staging_token: String,
    pub received_at: i64,
}
pub struct ChunkPage {
    pub chunks: Vec<AcceptedChunk>,
    pub has_more: bool,
}
pub(crate) fn decode_manifest(document: Value) -> Result<Manifest, Error> {
    let files: Vec<openmis_domain::transfer::File> =
        serde_json::from_value(document.get("files").cloned().ok_or(Error::Unavailable)?)
            .map_err(|_| Error::Unavailable)?;
    let manifest = Manifest::build(
        files
            .into_iter()
            .map(|f| FileInput {
                file_key: f.file_key,
                logical_path: f.logical_path,
                size_bytes: f.size_bytes,
            })
            .collect(),
        Limits {
            max_files: 10_000,
            max_total_bytes: u64::MAX,
            max_manifest_bytes: 8_388_608,
        },
    )
    .map_err(|_| Error::Unavailable)?;
    if serde_json::to_value(&manifest).map_err(|_| Error::Unavailable)? != document {
        return Err(Error::Unavailable);
    }
    Ok(manifest)
}
pub(super) fn decode(row: &sqlx::postgres::PgRow) -> Result<Transfer, Error> {
    let manifest = decode_manifest(row.get("manifest"))?;
    let state: String = row.get("state");
    Ok(Transfer {
        id: row.get("id"),
        principal: row.get("principal"),
        identity: row.get("identity"),
        manifest,
        owner: serde_json::from_value(row.get("owner")).map_err(|_| Error::Unavailable)?,
        resource: row.get("resource"),
        staging_key: row.get("staging_key"),
        manifest_revision: row.get("manifest_revision"),
        created_at: row.get("created_at"),
        expires_at: row.get("expires_at"),
        state: serde_json::from_value(Value::String(state)).map_err(|_| Error::Unavailable)?,
        received_chunks: u64::try_from(row.get::<i64, _>("received_chunks"))
            .map_err(|_| Error::Unavailable)?,
        version: row.get("version"),
        operation_id: row.get("operation_id"),
    })
}
pub(super) async fn by_key(
    c: &mut PgConnection,
    actor: &str,
    key: &str,
) -> Result<Option<Transfer>, Error> {
    sqlx::query("SELECT * FROM openmis_control.transfer WHERE installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) AND principal=$1 AND idempotency_key=$2")
        .bind(actor).bind(key).fetch_optional(c).await.map_err(fail)?.as_ref().map(decode).transpose()
}
pub(super) async fn locked(c: &mut PgConnection, actor: &str, id: &str) -> Result<Transfer, Error> {
    sqlx::query("SELECT * FROM openmis_control.transfer WHERE installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) AND principal=$1 AND id=$2 FOR UPDATE")
        .bind(actor).bind(id).fetch_optional(c).await.map_err(fail)?.as_ref().map(decode).transpose()?.ok_or(Error::NotFound)
}
impl ControlStore {
    /// Internal exact-key lookup. The service must recheck current visibility.
    pub async fn transfer_by_key(&self, actor: &str, key: &str) -> Result<Option<Transfer>, Error> {
        identifier(actor)?;
        identifier(key)?;
        let mut c = self.pool.acquire().await.map_err(fail)?;
        by_key(&mut c, actor, key).await
    }
    pub async fn transfer_checksums(
        &self,
        actor: &str,
        id: &str,
    ) -> Result<Option<std::collections::BTreeMap<String, String>>, Error> {
        let transfer = self.transfer(actor, id).await?;
        let document: Option<Value> = sqlx::query_scalar(
            "SELECT checksums FROM openmis_control.transfer_verification WHERE transfer_id=$1",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .map_err(fail)?;
        let Some(document) = document else {
            return Ok(None);
        };
        let values: std::collections::BTreeMap<String, String> =
            serde_json::from_value(document).map_err(|_| Error::Unavailable)?;
        if values.len() != transfer.manifest.files().len()
            || transfer
                .manifest
                .files()
                .iter()
                .any(|f| !values.contains_key(&f.file_key))
            || values.values().any(|v| digest(v).is_err())
        {
            return Err(Error::Unavailable);
        }
        Ok(Some(values))
    }
    pub async fn transfer(&self, actor: &str, id: &str) -> Result<Transfer, Error> {
        identifier(actor)?;
        identifier(id)?;
        let row=sqlx::query("SELECT * FROM openmis_control.transfer WHERE installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) AND principal=$1 AND id=$2")
            .bind(actor).bind(id).fetch_optional(&self.pool).await.map_err(fail)?.ok_or(Error::NotFound)?;
        decode(&row)
    }
    /// A bounded internal page; the public service adds canonical authorization
    /// and opaque cursor binding. Private staging tokens must never be serialized.
    pub async fn transfer_chunks(
        &self,
        actor: &str,
        id: &str,
        after: Option<u64>,
        limit: usize,
    ) -> Result<ChunkPage, Error> {
        if !(1..=256).contains(&limit) {
            return Err(Error::Invalid);
        }
        let transfer = self.transfer(actor, id).await?;
        let after = after
            .map(i64::try_from)
            .transpose()
            .map_err(|_| Error::Invalid)?
            .unwrap_or(-1);
        let rows = sqlx::query("SELECT chunk_index,sha256,staging_token,received_at FROM openmis_control.transfer_chunk WHERE transfer_id=$1 AND chunk_index>$2 ORDER BY chunk_index LIMIT $3")
            .bind(id).bind(after).bind((limit + 1) as i64).fetch_all(&self.pool).await.map_err(fail)?;
        let has_more = rows.len() > limit;
        let chunks = rows
            .into_iter()
            .take(limit)
            .map(|r| {
                let index = u64::try_from(r.get::<i64, _>("chunk_index"))
                    .map_err(|_| Error::Unavailable)?;
                Ok(AcceptedChunk {
                    chunk: transfer
                        .manifest
                        .chunk(index)
                        .map_err(|_| Error::Unavailable)?,
                    sha256: r.get("sha256"),
                    staging_token: r.get("staging_token"),
                    received_at: r.get("received_at"),
                })
            })
            .collect::<Result<_, Error>>()?;
        Ok(ChunkPage { chunks, has_more })
    }
}
