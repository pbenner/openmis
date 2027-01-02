//! Canonical read services. Persisted checkpoints bind every route argument;
//! resumption still passes through fresh native authorization/publication checks.
use super::representation;
use openmis_compatibility::openbis_7_0::{
    access::AccessDirectory,
    history::{HistoryBrowse, HistoryReader},
    records::{Browse, ReadBarrier, ReadError, ReadSettings, RecordKind, RecordReader},
    relations::{Direction, RelationBrowse, RelationReader},
};
use openmis_contracts::{
    dto,
    values::{Nullable, Presence},
};
use openmis_coordination::{
    control::ControlStore,
    operation::OperationError,
    publication::{Publication, RecordPermit},
};
use openmis_domain::relations::{Endpoint, RelationKind};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use sqlx::PgPool;

pub struct RecordServices {
    control: ControlStore,
    pool: PgPool,
    settings: ReadSettings,
    access: AccessDirectory,
    publication: Publication,
    records: RecordReader<Publication>,
    relations: RelationReader<Publication>,
    history: HistoryReader<Publication>,
}
mod visibility;
pub struct Page<T> {
    pub value: T,
    pub revision: String,
}
pub struct PageRequest {
    pub limit: u32,
    pub cursor: Option<String>,
}
pub(super) fn cursor_error(error: OperationError) -> ReadError {
    match error {
        OperationError::Invalid => ReadError::Invalid,
        OperationError::Capacity => ReadError::Capacity,
        _ => ReadError::Unavailable,
    }
}
pub(super) fn page_info(next: Option<String>) -> dto::PageInfo {
    dto::PageInfo {
        has_more: next.is_some(),
        next_cursor: next.map_or(Nullable::Null, Nullable::Value),
        index_status: Presence::Missing,
        index_generation: Presence::Missing,
    }
}
impl RecordServices {
    pub fn new(
        pool: PgPool,
        access: AccessDirectory,
        publication: Publication,
        control: ControlStore,
        settings: ReadSettings,
    ) -> Result<Self, ReadError> {
        Ok(Self {
            pool: pool.clone(),
            settings,
            access: access.clone(),
            publication: publication.clone(),
            records: RecordReader::new(
                pool.clone(),
                access.clone(),
                publication.clone(),
                settings,
            )?,
            relations: RelationReader::new(
                pool.clone(),
                access.clone(),
                publication.clone(),
                settings,
            )?,
            history: HistoryReader::new(pool, access, publication, settings)?,
            control,
        })
    }
    pub(crate) fn page_reader<'a>(
        &'a self,
        page: &'a mut RecordPermit,
    ) -> Result<RecordReader<impl ReadBarrier + 'a>, ReadError> {
        RecordReader::new(
            self.pool.clone(),
            self.access.clone(),
            page.serial_reads(&self.publication)?,
            self.settings,
        )
    }
    async fn restore<T: DeserializeOwned>(
        &self,
        actor: &str,
        query: &Value,
        token: Option<&str>,
    ) -> Result<Option<T>, ReadError> {
        match token {
            None => Ok(None),
            Some(token) => serde_json::from_value(
                self.control
                    .resolve_read_cursor(actor, query, token)
                    .await
                    .map_err(cursor_error)?,
            )
            .map(Some)
            .map_err(|_| ReadError::Unavailable),
        }
    }
    async fn save<T: Serialize>(
        &self,
        actor: &str,
        query: &Value,
        next: Option<T>,
    ) -> Result<Option<String>, ReadError> {
        match next {
            None => Ok(None),
            Some(next) => self
                .control
                .save_read_cursor(
                    actor,
                    query,
                    &serde_json::to_value(next).map_err(|_| ReadError::Unavailable)?,
                )
                .await
                .map(Some)
                .map_err(cursor_error),
        }
    }
    pub async fn detail(
        &self,
        actor: &str,
        now: i64,
        kind: RecordKind,
        id: &str,
    ) -> Result<dto::Entity, ReadError> {
        representation::entity(&self.records.detail(actor, now, kind, id).await?)
            .map_err(|_| ReadError::Unavailable)
    }
    pub async fn entities(
        &self,
        actor: &str,
        now: i64,
        kind: RecordKind,
        page: PageRequest,
    ) -> Result<Page<dto::EntityPage>, ReadError> {
        let query = json!({"route":"entities","kind":kind.name(),"limit":page.limit});
        let after = self.restore(actor, &query, page.cursor.as_deref()).await?;
        let native = self
            .records
            .list(
                actor,
                now,
                kind,
                Browse {
                    after,
                    limit: page.limit,
                },
            )
            .await?;
        let items = native
            .items
            .iter()
            .map(representation::entity)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| ReadError::Unavailable)?;
        let next = self.save(actor, &query, native.next).await?;
        Ok(Page {
            value: dto::EntityPage {
                items,
                page: page_info(next),
            },
            revision: native.revision,
        })
    }
    pub async fn relations(
        &self,
        actor: &str,
        now: i64,
        root: Endpoint,
        direction: Direction,
        kind: Option<RelationKind>,
        page: PageRequest,
    ) -> Result<Page<dto::RelationPage>, ReadError> {
        let query = json!({"route":"relations","root_kind":format!("{:?}",root.kind),"root_id":root.id,"direction":format!("{direction:?}"),"kind":kind.map(|k|format!("{k:?}")),"limit":page.limit});
        let after = self.restore(actor, &query, page.cursor.as_deref()).await?;
        let native = self
            .relations
            .list(
                actor,
                now,
                &root,
                RelationBrowse {
                    after,
                    limit: page.limit,
                    direction,
                    kind,
                },
            )
            .await?;
        let items = native
            .items
            .iter()
            .map(representation::relation)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| ReadError::Unavailable)?;
        let next = self.save(actor, &query, native.next).await?;
        Ok(Page {
            value: dto::RelationPage {
                items,
                page: page_info(next),
            },
            revision: native.revision,
        })
    }
    pub async fn history(
        &self,
        actor: &str,
        now: i64,
        kind: RecordKind,
        id: &str,
        page: PageRequest,
    ) -> Result<Page<dto::HistoryPage>, ReadError> {
        let query = json!({"route":"history","kind":kind.name(),"id":id,"limit":page.limit});
        let after = self.restore(actor, &query, page.cursor.as_deref()).await?;
        let native = self
            .history
            .list(
                actor,
                now,
                kind,
                id,
                HistoryBrowse {
                    after,
                    limit: page.limit,
                },
            )
            .await?;
        let items = native
            .items
            .iter()
            .map(representation::history)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| ReadError::Unavailable)?;
        let next = self.save(actor, &query, native.next).await?;
        Ok(Page {
            value: dto::HistoryPage {
                items,
                page: page_info(next),
            },
            revision: native.revision,
        })
    }
}

pub struct StandaloneRecords {
    pub pool: PgPool,
    pub publication: Publication,
    pub control: ControlStore,
}
impl StandaloneRecords {
    pub async fn spaces(
        &self,
        actor: &str,
        id: Option<&str>,
        request: PageRequest,
    ) -> Result<Page<dto::EntityPage>, ReadError> {
        use super::standalone::{COLLECTION, entity};
        use openmis_coordination::publication::{PublicationError, ReadKind};
        use sha2::{Digest, Sha256};
        let query = json!({"kind":COLLECTION,"limit":request.limit});
        let after = match request.cursor {
            Some(token) => Some(
                self.control
                    .resolve_read_cursor(actor, &query, &token)
                    .await
                    .map_err(cursor_error)?
                    .as_str()
                    .ok_or(ReadError::Invalid)?
                    .to_owned(),
            ),
            None => None,
        };
        let bytes = self
            .publication
            .read_json(ReadKind::Record, vec![COLLECTION.into()], || async {
                let mut conn = self
                    .pool
                    .acquire()
                    .await
                    .map_err(|_| PublicationError::Unavailable)?;
                let rows = openmis_compatibility::standalone::spaces::list(
                    &mut conn,
                    actor,
                    id,
                    after.as_deref(),
                    request.limit + 1,
                )
                .await
                .map_err(|_| PublicationError::Unavailable)?;
                rows.iter()
                    .map(|s| entity(s).map_err(|_| PublicationError::Verification))
                    .collect::<Result<Vec<_>, _>>()
            })
            .await
            .map_err(|_| ReadError::Unavailable)?;
        let mut items: Vec<dto::Entity> =
            serde_json::from_slice(&bytes).map_err(|_| ReadError::Unavailable)?;
        let more = items.len() > request.limit as usize;
        items.truncate(request.limit as usize);
        let next = if more {
            let key = &items.last().ok_or(ReadError::Invalid)?.id.0;
            Some(
                self.control
                    .save_read_cursor(actor, &query, &json!(key))
                    .await
                    .map_err(cursor_error)?,
            )
        } else {
            None
        };
        let value = dto::EntityPage {
            items,
            page: page_info(next),
        };
        let revision = format!(
            "{:x}",
            Sha256::digest(serde_json::to_vec(&value).map_err(|_| ReadError::Unavailable)?)
        );
        Ok(Page { value, revision })
    }
}
