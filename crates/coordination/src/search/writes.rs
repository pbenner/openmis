use super::{Batch, Lease, SearchError, Stamp, state, valid_id, valid_kind};
use crate::control::ControlStore;
use openmis_domain::search::{Field, Scalar, Schema, Value};
use sqlx::{PgConnection, Row};

const MAX_BATCH_BYTES: usize = 16 * 1024 * 1024;
const MAX_BATCH_FIELDS: usize = 65536;
struct Encoded {
    kind: String,
    id: String,
    revision: String,
    names: Vec<String>,
    documents: Vec<String>,
    nulls: Vec<bool>,
    equality: Vec<Vec<u8>>,
    order: Vec<Option<Vec<u8>>>,
    texts: Vec<Option<Vec<u8>>>,
}
fn encode(batch: &Batch<'_>) -> Result<Vec<Encoded>, SearchError> {
    if batch.upserts.len() + batch.deletes.len() > 256
        || batch.acknowledged.len() > 256
        || batch.acknowledged.iter().any(|id| !valid_id(id, 512))
        || batch
            .deletes
            .iter()
            .any(|(kind, id)| !valid_kind(kind) || !valid_id(id, 1024))
    {
        return Err(SearchError::Invalid);
    }
    let mut bytes = 0_usize;
    let mut fields = 0_usize;
    let mut result = Vec::new();
    let mut identities = std::collections::BTreeSet::new();
    for doc in batch.upserts {
        let r = &doc.record;
        if !valid_kind(&r.kind)
            || !valid_id(&r.id, 1024)
            || !valid_id(&doc.source_revision, 2048)
            || !identities.insert((&r.kind, &r.id))
        {
            return Err(SearchError::Invalid);
        }
        let mut row = Encoded {
            kind: r.kind.clone(),
            id: r.id.clone(),
            revision: doc.source_revision.clone(),
            names: vec![],
            documents: vec![],
            nulls: vec![],
            equality: vec![],
            order: vec![],
            texts: vec![],
        };
        let id_value = Value::Scalar(Scalar::Text(r.id.clone()));
        for (field, value) in r
            .fields()
            .iter()
            .chain(std::iter::once((&Field::Id, &id_value)))
        {
            let definition = batch.schema.definition(field)?;
            let name = field.name();
            let document = serde_json::to_string(value).map_err(|_| SearchError::Invalid)?;
            let equality = definition.equality_key(value)?;
            let order = match definition.order_key(Some(value)) {
                Ok(v) => Some(v),
                Err(openmis_domain::search::Error::InvalidSort) => None,
                Err(e) => return Err(e.into()),
            };
            let text = match value {
                Value::Scalar(
                    Scalar::Text(s)
                    | Scalar::MultilineText(s)
                    | Scalar::Hyperlink(s)
                    | Scalar::Xml(s),
                ) => Some(s.as_bytes().to_vec()),
                _ => None,
            };
            bytes = bytes.saturating_add(
                name.len()
                    + document.len()
                    + equality.len()
                    + order.as_ref().map_or(0, Vec::len)
                    + text.as_ref().map_or(0, Vec::len),
            );
            fields += 1;
            if bytes > MAX_BATCH_BYTES || fields > MAX_BATCH_FIELDS {
                return Err(SearchError::Capacity);
            }
            row.names.push(name);
            row.documents.push(document);
            row.nulls.push(*value == Value::Null);
            row.equality.push(equality);
            row.order.push(order);
            row.texts.push(text);
        }
        result.push(row);
    }
    Ok(result)
}
async fn acknowledge(
    c: &mut PgConnection,
    lease: &Lease,
    ids: &[String],
) -> Result<(), SearchError> {
    if ids.len() > 256
        || ids.iter().any(|id| !valid_id(id, 512))
        || ids.iter().collect::<std::collections::BTreeSet<_>>().len() != ids.len()
    {
        return Err(SearchError::Invalid);
    }
    let n=sqlx::query("DELETE FROM openmis_control.search_pending WHERE installation_id=$1 AND operation_id=ANY($2)")
        .bind(&lease.installation).bind(ids).execute(c).await?.rows_affected();
    if n != ids.len() as u64 {
        return Err(SearchError::Stale);
    }
    Ok(())
}
impl ControlStore {
    pub async fn search_apply(
        &self,
        lease: &mut Lease,
        batch: Batch<'_>,
        seconds: u32,
    ) -> Result<(), SearchError> {
        if !(1..=300).contains(&seconds) || (lease.scan_complete && !batch.scan_complete) {
            return Err(SearchError::Invalid);
        }
        let records = encode(&batch)?;
        let schema =
            serde_json::to_value(batch.schema.properties()).map_err(|_| SearchError::Invalid)?;
        if schema.to_string().len() > MAX_BATCH_BYTES
            || batch
                .checkpoint
                .is_some_and(|v| v.to_string().len() > 16384)
        {
            return Err(SearchError::Capacity);
        }
        let mut tx = self.pool.begin().await?;
        state::check(&mut tx, lease).await?;
        for (kind, id) in batch.deletes {
            sqlx::query("DELETE FROM openmis_control.search_record WHERE generation=$1 AND kind=$2 AND id=$3").bind(&lease.generation).bind(kind).bind(id).execute(&mut *tx).await?;
        }
        for row in records {
            sqlx::query("INSERT INTO openmis_control.search_record(generation,kind,id,source_revision) VALUES($1,$2,$3,$4) ON CONFLICT(generation,kind,id) DO UPDATE SET source_revision=EXCLUDED.source_revision")
                .bind(&lease.generation).bind(&row.kind).bind(&row.id).bind(&row.revision).execute(&mut *tx).await?;
            sqlx::query("DELETE FROM openmis_control.search_field WHERE generation=$1 AND kind=$2 AND id=$3").bind(&lease.generation).bind(&row.kind).bind(&row.id).execute(&mut *tx).await?;
            sqlx::query("INSERT INTO openmis_control.search_field(generation,kind,id,field,value_document,is_null,equality_key,order_key,text_value) SELECT $1,$2,$3,* FROM unnest($4::text[],$5::text[],$6::boolean[],$7::bytea[],$8::bytea[],$9::bytea[])")
                .bind(&lease.generation).bind(&row.kind).bind(&row.id).bind(row.names).bind(row.documents).bind(row.nulls).bind(row.equality).bind(row.order).bind(row.texts).execute(&mut *tx).await?;
        }
        // The row lock prevents another worker from stealing the claim while a
        // batch is written; an expired claim still cannot renew itself at commit.
        state::check(&mut tx, lease).await?;
        acknowledge(&mut tx, lease, batch.acknowledged).await?;
        sqlx::query("UPDATE openmis_control.search_projection_state SET checkpoint=$2,scan_complete=$3,schema_document=$4,step=step+1,lease_until=clock_timestamp()+make_interval(secs=>$5) WHERE installation_id=$1")
            .bind(&lease.installation).bind(batch.checkpoint).bind(batch.scan_complete).bind(schema).bind(f64::from(seconds)).execute(&mut *tx).await?;
        if batch.scan_complete {
            sqlx::query("UPDATE openmis_control.derived_search_generation SET rebuilt_epoch=$2 WHERE installation_id=$1 AND revision=$3 AND NOT EXISTS(SELECT 1 FROM openmis_control.search_pending WHERE installation_id=$1)")
                .bind(&lease.installation).bind(lease.epoch).bind(lease.legacy_revision).execute(&mut *tx).await?;
        }
        tx.commit().await?;
        lease.step += 1;
        lease.checkpoint = batch.checkpoint.cloned();
        lease.scan_complete = batch.scan_complete;
        Ok(())
    }
    /// Consume only the named completed events before beginning a fresh scan.
    /// Later publications remain queued, including lower sequence/order values.
    pub async fn search_restart(
        &self,
        lease: &mut Lease,
        acknowledged: &[String],
    ) -> Result<(), SearchError> {
        let mut tx = self.pool.begin().await?;
        state::check(&mut tx, lease).await?;
        acknowledge(&mut tx, lease, acknowledged).await?;
        let row=sqlx::query("UPDATE openmis_control.search_projection_state SET generation=gen_random_uuid()::text,checkpoint=NULL,scan_complete=false,schema_document='{}',step=step+1 WHERE installation_id=$1 RETURNING generation,step")
            .bind(&lease.installation).fetch_one(&mut *tx).await?;
        tx.commit().await?;
        lease.generation = row.get("generation");
        lease.step = row.get("step");
        lease.checkpoint = None;
        lease.scan_complete = false;
        Ok(())
    }
    pub async fn search_schema(&self, stamp: &Stamp) -> Result<Schema, SearchError> {
        self.search_recheck(stamp).await?;
        let value:serde_json::Value=sqlx::query_scalar("SELECT schema_document FROM openmis_control.search_projection_state WHERE generation=$1")
            .bind(&stamp.generation).fetch_optional(&self.pool).await?.ok_or(SearchError::Stale)?;
        let schema =
            Schema::new(serde_json::from_value(value).map_err(|_| SearchError::Unavailable)?)?;
        self.search_recheck(stamp).await?;
        Ok(schema)
    }
    pub async fn search_collect_retired(&self, limit: u16) -> Result<u64, SearchError> {
        if !(1..=256).contains(&limit) {
            return Err(SearchError::Invalid);
        }
        Ok(sqlx::query("WITH obsolete AS (SELECT r.generation,r.kind,r.id FROM openmis_control.search_record r WHERE NOT EXISTS(SELECT 1 FROM openmis_control.search_projection_state s WHERE s.generation=r.generation) ORDER BY r.generation,r.kind,r.id LIMIT $1 FOR UPDATE SKIP LOCKED) DELETE FROM openmis_control.search_record r USING obsolete o WHERE (r.generation,r.kind,r.id)=(o.generation,o.kind,o.id)")
            .bind(i64::from(limit)).execute(&self.pool).await?.rows_affected())
    }
}
