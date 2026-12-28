use super::{catalog, *};
use crate::openbis_7_0::{
    access::AccessDirectory,
    records::{
        ACCESS_RESOURCE, DEFINITION_RESOURCE, ReadBarrier, ReadError, ReadSettings, RecordKind,
    },
};
use openmis_domain::authorization::{Action, authorize_definition, instance_administrator};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DefinitionQuery {
    Types(RecordKind),
    Properties,
    Vocabularies,
    Terms(String),
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Definition {
    Type(Box<NativeDefinition<EntityType>>),
    Property(Box<NativeDefinition<PropertyDefinition>>),
    Vocabulary(NativeDefinition<Vocabulary>),
    Term(NativeDefinition<VocabularyTerm>),
}
impl Definition {
    fn id(&self) -> i64 {
        match self {
            Self::Type(r) => r.technical_id,
            Self::Property(r) => r.technical_id,
            Self::Vocabulary(r) => r.technical_id,
            Self::Term(r) => r.technical_id,
        }
    }
    fn revision_mut(&mut self) -> &mut String {
        match self {
            Self::Type(r) => &mut r.entity.revision,
            Self::Property(r) => &mut r.entity.revision,
            Self::Vocabulary(r) => &mut r.entity.revision,
            Self::Term(r) => &mut r.entity.revision,
        }
    }
    pub fn revision(&self) -> &str {
        match self {
            Self::Type(r) => &r.entity.revision,
            Self::Property(r) => &r.entity.revision,
            Self::Vocabulary(r) => &r.entity.revision,
            Self::Term(r) => &r.entity.revision,
        }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DefinitionCursor {
    after: i64,
    principal: String,
    query: DefinitionQuery,
    revision: String,
    limit: u32,
}
pub struct DefinitionView {
    pub item: Definition,
    pub show_internal: bool,
}
pub struct DefinitionPage {
    pub items: Vec<Definition>,
    pub show_internal: bool,
    pub next: Option<DefinitionCursor>,
    pub revision: String,
}
pub struct DefinitionReader<B> {
    pool: PgPool,
    access: AccessDirectory,
    barrier: B,
    settings: ReadSettings,
}
fn validate_text(value: &str) -> Result<(), ReadError> {
    if value.is_empty() || value.len() > 512 || value.contains('\0') {
        Err(ReadError::Invalid)
    } else {
        Ok(())
    }
}
impl DefinitionQuery {
    fn restrict_internal_read(&self, internal: bool) -> bool {
        // Native V3 exposes managed entity types to observers. Their write
        // protection is separate from visibility of internal properties.
        internal && !matches!(self, Self::Types(_))
    }
    fn validate(&self) -> Result<(), ReadError> {
        match self {
            Self::Types(RecordKind::Spaces | RecordKind::Projects) => Err(ReadError::Invalid),
            Self::Terms(code) => validate_text(code),
            _ => Ok(()),
        }
    }
}
impl<B: ReadBarrier> DefinitionReader<B> {
    pub fn new(
        pool: PgPool,
        access: AccessDirectory,
        barrier: B,
        settings: ReadSettings,
    ) -> Result<Self, ReadError> {
        if !(1..=200).contains(&settings.max_page_size)
            || settings.max_scan < settings.max_page_size
            || settings.max_scan > 65536
            || !(1024..=67_108_864).contains(&settings.max_native_bytes)
            || settings.deadline.is_zero()
            || settings.deadline > Duration::from_secs(60)
        {
            return Err(ReadError::Invalid);
        }
        Ok(Self {
            pool,
            access,
            barrier,
            settings,
        })
    }
    pub async fn detail(
        &self,
        actor: &str,
        now: i64,
        query: DefinitionQuery,
        code: &str,
    ) -> Result<DefinitionView, ReadError> {
        validate_text(actor)?;
        validate_text(code)?;
        query.validate()?;
        if matches!(query, DefinitionQuery::Terms(_)) {
            return Err(ReadError::Invalid);
        }
        tokio::time::timeout(self.settings.deadline, async {
            let resources = vec![ACCESS_RESOURCE.into(), DEFINITION_RESOURCE.into()];
            let permit = self.barrier.enter(resources.clone()).await?;
            let mut tx = self
                .pool
                .begin()
                .await
                .map_err(|_| ReadError::Unavailable)?;
            sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
                .execute(&mut *tx)
                .await
                .map_err(|_| ReadError::Unavailable)?;
            let context = self
                .access
                .current_in(&mut tx, actor)
                .await
                .map_err(|_| ReadError::Unavailable)?
                .ok_or(ReadError::NotFound)?;
            let head = catalog::heads(&mut tx, &query, 0, 1, Some(code))
                .await?
                .pop()
                .ok_or(ReadError::NotFound)?;
            authorize_definition(
                &context,
                Action::Read,
                query.restrict_internal_read(head.internal),
                now,
            )
            .map_err(|_| ReadError::NotFound)?;
            catalog::size(&mut tx, &query, head.id, self.settings.max_native_bytes).await?;
            let mut item = catalog::load(&mut tx, &query, &head).await?;
            let publication = self.barrier.record_revision(&permit, &resources)?;
            let revision = item.revision_mut();
            *revision = combine_revision(revision, &publication);
            tx.commit().await.map_err(|_| ReadError::Unavailable)?;
            self.barrier.finish(permit).await?;
            Ok(DefinitionView {
                item,
                show_internal: instance_administrator(&context, now),
            })
        })
        .await
        .map_err(|_| ReadError::Unavailable)?
    }
    pub async fn list(
        &self,
        actor: &str,
        now: i64,
        query: DefinitionQuery,
        after: Option<DefinitionCursor>,
        limit: u32,
    ) -> Result<DefinitionPage, ReadError> {
        validate_text(actor)?;
        query.validate()?;
        if limit == 0
            || limit > self.settings.max_page_size
            || after.as_ref().is_some_and(|c| {
                c.principal != actor || c.query != query || c.limit != limit || c.after <= 0
            })
        {
            return Err(ReadError::Invalid);
        }
        tokio::time::timeout(self.settings.deadline, async {
            let resources = vec![ACCESS_RESOURCE.into(), DEFINITION_RESOURCE.into()];
            let permit = self.barrier.enter(resources.clone()).await?;
            let revision = self.barrier.cursor_revision(&permit).to_owned();
            if after.as_ref().is_some_and(|c| c.revision != revision) {
                return Err(ReadError::StaleCursor);
            }
            let publication = self.barrier.record_revision(&permit, &resources)?;
            let mut tx = self
                .pool
                .begin()
                .await
                .map_err(|_| ReadError::Unavailable)?;
            sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
                .execute(&mut *tx)
                .await
                .map_err(|_| ReadError::Unavailable)?;
            let context = self
                .access
                .current_in(&mut tx, actor)
                .await
                .map_err(|_| ReadError::Unavailable)?
                .ok_or(ReadError::NotFound)?;
            authorize_definition(&context, Action::Read, false, now)
                .map_err(|_| ReadError::NotFound)?;
            if let DefinitionQuery::Terms(code) = &query {
                let head =
                    catalog::heads(&mut tx, &DefinitionQuery::Vocabularies, 0, 1, Some(code))
                        .await?
                        .pop()
                        .ok_or(ReadError::NotFound)?;
                authorize_definition(&context, Action::Read, head.internal, now)
                    .map_err(|_| ReadError::NotFound)?;
            }
            let mut scanned = 0_u32;
            let mut position = after.map_or(0, |c| c.after);
            let mut items = Vec::new();
            let mut more = false;
            let mut remaining = self.settings.max_native_bytes;
            'scan: loop {
                let batch = catalog::heads(&mut tx, &query, position, 256, None).await?;
                let exhausted = batch.len() < 256;
                for head in batch {
                    scanned += 1;
                    if scanned > self.settings.max_scan {
                        return Err(ReadError::Capacity);
                    }
                    position = head.id;
                    if authorize_definition(
                        &context,
                        Action::Read,
                        query.restrict_internal_read(head.internal),
                        now,
                    )
                    .is_err()
                    {
                        continue;
                    }
                    if items.len() == limit as usize {
                        more = true;
                        break 'scan;
                    }
                    let size = catalog::size(&mut tx, &query, head.id, remaining).await?;
                    remaining -= size;
                    let mut item = catalog::load(&mut tx, &query, &head).await?;
                    let revision = item.revision_mut();
                    *revision = combine_revision(revision, &publication);
                    items.push(item);
                }
                if exhausted {
                    break;
                }
            }
            let next = if more {
                Some(DefinitionCursor {
                    after: items.last().ok_or(ReadError::Unavailable)?.id(),
                    principal: actor.into(),
                    query,
                    revision: revision.clone(),
                    limit,
                })
            } else {
                None
            };
            tx.commit().await.map_err(|_| ReadError::Unavailable)?;
            self.barrier.finish(permit).await?;
            Ok(DefinitionPage {
                items,
                show_internal: instance_administrator(&context, now),
                next,
                revision,
            })
        })
        .await
        .map_err(|_| ReadError::Unavailable)?
    }
}
