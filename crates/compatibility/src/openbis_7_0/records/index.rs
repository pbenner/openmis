//! Internal read-only projection source. These unredacted records must only go
//! to the private index worker, never directly to an HTTP/SDK response.
use super::{
    ACCESS_RESOURCE, CanonicalRecord, DEFINITION_RESOURCE, ReadBarrier, ReadError, RecordKind,
    query, query_resource, record_resource,
};
use openmis_domain::search::{Kind, Multiplicity, Schema, ValueType};
use serde::{Deserialize, Serialize};
use sqlx::{PgPool, Row};
use std::{collections::BTreeMap, time::Duration};

const KINDS: [RecordKind; 5] = [
    RecordKind::Spaces,
    RecordKind::Projects,
    RecordKind::Collections,
    RecordKind::Objects,
    RecordKind::Datasets,
];
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scan {
    kind: usize,
    after: i64,
}
pub struct IndexPage {
    pub records: Vec<CanonicalRecord>,
    pub next: Option<Scan>,
}
pub struct IndexSource<B> {
    pool: PgPool,
    barrier: B,
    max_bytes: usize,
    deadline: Duration,
}
pub fn resources() -> Vec<String> {
    let mut r = vec![ACCESS_RESOURCE.into(), DEFINITION_RESOURCE.into()];
    r.extend(KINDS.into_iter().map(query_resource));
    r
}
impl<B: ReadBarrier> IndexSource<B> {
    pub fn new(
        pool: PgPool,
        barrier: B,
        max_bytes: usize,
        deadline: Duration,
    ) -> Result<Self, ReadError> {
        if !(1024..=64 * 1024 * 1024).contains(&max_bytes)
            || deadline.is_zero()
            || deadline > Duration::from_secs(60)
        {
            return Err(ReadError::Invalid);
        }
        Ok(Self {
            pool,
            barrier,
            max_bytes,
            deadline,
        })
    }
    pub async fn page(&self, after: Option<&Scan>, limit: u16) -> Result<IndexPage, ReadError> {
        if !(1..=256).contains(&limit)
            || after.is_some_and(|s| s.kind >= KINDS.len() || s.after < 0)
        {
            return Err(ReadError::Invalid);
        }
        let scan = after.cloned().unwrap_or(Scan { kind: 0, after: 0 });
        tokio::time::timeout(self.deadline, async {
            let permit = self.barrier.enter(resources()).await?;
            let mut tx = self
                .pool
                .begin()
                .await
                .map_err(|_| ReadError::Unavailable)?;
            query::snapshot(&mut tx).await?;
            let heads =
                query::after(&mut tx, KINDS[scan.kind], scan.after, u32::from(limit) + 1).await?;
            let more = heads.len() > usize::from(limit);
            let mut records = Vec::new();
            let mut bytes = 0_usize;
            let mut last = scan.after;
            for h in heads.into_iter().take(usize::from(limit)) {
                bytes = bytes.saturating_add(query::native_bytes(&mut tx, &h).await?);
                if bytes > self.max_bytes {
                    return Err(ReadError::Capacity);
                }
                last = h.technical_id;
                records.push(query::record(&mut tx, &h).await?);
            }
            let next = if more {
                Some(Scan {
                    kind: scan.kind,
                    after: last,
                })
            } else if scan.kind + 1 < KINDS.len() {
                Some(Scan {
                    kind: scan.kind + 1,
                    after: 0,
                })
            } else {
                None
            };
            tx.commit().await.map_err(|_| ReadError::Unavailable)?;
            self.barrier.finish(permit).await?;
            Ok(IndexPage { records, next })
        })
        .await
        .map_err(|_| ReadError::Unavailable)?
    }
    pub async fn records(
        &self,
        ids: &[(RecordKind, String)],
    ) -> Result<Vec<Option<CanonicalRecord>>, ReadError> {
        if ids.len() > 256 || ids.iter().any(|(_, id)| super::validate_id(id).is_err()) {
            return Err(ReadError::Invalid);
        }
        tokio::time::timeout(self.deadline, async {
            // A delta reads exact identities. Concurrent edits to other
            // records must not invalidate this bounded read. A full scan
            // above still depends on the complete record classes.
            let mut scopes = vec![ACCESS_RESOURCE.into(), DEFINITION_RESOURCE.into()];
            scopes.extend(ids.iter().map(|(kind, id)| record_resource(*kind, id)));
            let permit = self.barrier.enter(scopes).await?;
            let mut tx = self
                .pool
                .begin()
                .await
                .map_err(|_| ReadError::Unavailable)?;
            query::snapshot(&mut tx).await?;
            let mut result = Vec::new();
            let mut bytes = 0_usize;
            for (kind, id) in ids {
                let record = if let Some(h) = query::head(&mut tx, *kind, id).await? {
                    bytes = bytes.saturating_add(query::native_bytes(&mut tx, &h).await?);
                    if bytes > self.max_bytes {
                        return Err(ReadError::Capacity);
                    }
                    Some(query::record(&mut tx, &h).await?)
                } else {
                    None
                };
                result.push(record);
            }
            tx.commit().await.map_err(|_| ReadError::Unavailable)?;
            self.barrier.finish(permit).await?;
            Ok(result)
        })
        .await
        .map_err(|_| ReadError::Unavailable)?
    }
    pub async fn schema(&self) -> Result<Schema, ReadError> {
        tokio::time::timeout(self.deadline,async {
            let permit=self.barrier.enter(vec![ACCESS_RESOURCE.into(), DEFINITION_RESOURCE.into()]).await?;
            let mut tx=self.pool.begin().await.map_err(|_|ReadError::Unavailable)?;
            query::snapshot(&mut tx).await?;
            let rows=sqlx::query("SELECT CASE WHEN pt.is_managed_internally THEN '$'||pt.code ELSE pt.code END AS code,dt.code AS datatype,pt.is_multi_value AS multi,CASE WHEN v.is_managed_internally THEN '$'||v.code ELSE v.code END AS vocabulary FROM property_types pt JOIN data_types dt ON dt.id=pt.daty_id LEFT JOIN controlled_vocabularies v ON v.id=pt.covo_id ORDER BY pt.id LIMIT 65537")
                .fetch_all(&mut *tx).await.map_err(|_|ReadError::Unavailable)?;
            if rows.len()>65536 {return Err(ReadError::Capacity)}
            let mut properties=BTreeMap::new();let mut bytes=0_usize;
            for row in rows {
                let code:String=row.get("code");let datatype:&str=row.get("datatype");let multi:bool=row.get("multi");let vocabulary:Option<String>=row.get("vocabulary");
                bytes=bytes.saturating_add(code.len()+datatype.len()+vocabulary.as_ref().map_or(0,String::len));
                if bytes>self.max_bytes {return Err(ReadError::Capacity)}
                let value=value_type(datatype,multi,vocabulary)?;
                if properties.insert(code,value).is_some() {return Err(ReadError::Unavailable)}
            }
            let result=Schema::new(properties).map_err(|_|ReadError::Unavailable)?;
            tx.commit().await.map_err(|_|ReadError::Unavailable)?;
            self.barrier.finish(permit).await?;Ok(result)
        }).await.map_err(|_|ReadError::Unavailable)?
    }
}
fn value_type(
    datatype: &str,
    multi: bool,
    vocabulary: Option<String>,
) -> Result<ValueType, ReadError> {
    if multi && !matches!(datatype, "SAMPLE" | "CONTROLLEDVOCABULARY") {
        return Err(ReadError::Unavailable);
    }
    let kind = match datatype {
        "VARCHAR" | "ARRAY_STRING" => Kind::Text,
        "MULTILINE_VARCHAR" => Kind::MultilineText,
        "INTEGER" | "ARRAY_INTEGER" => Kind::Integer,
        "REAL" | "ARRAY_REAL" => Kind::Real,
        "BOOLEAN" => Kind::Boolean,
        "DATE" => Kind::Date,
        "TIMESTAMP" | "ARRAY_TIMESTAMP" => Kind::Timestamp,
        "HYPERLINK" => Kind::Hyperlink,
        "XML" => Kind::Xml,
        "JSON" => Kind::Json,
        "CONTROLLEDVOCABULARY" => Kind::Vocabulary,
        "SAMPLE" => Kind::Object,
        _ => return Err(ReadError::Unavailable),
    };
    let multiplicity = if datatype.starts_with("ARRAY_") {
        Multiplicity::OrderedArray
    } else if multi {
        Multiplicity::UnorderedSet
    } else {
        Multiplicity::Single
    };
    Ok(ValueType {
        kind,
        multiplicity,
        vocabulary,
    })
}
