//! Canonical, authorized native reads. Every public read requires an injected
//! publication boundary, including a final check before any record is returned.
//! SQL/row readers remain private implementation inputs, not transport handlers.
mod associated;
pub mod index;
pub(crate) mod query;
mod redaction;
mod types;
use super::{access::AccessDirectory, definitions::entity_type_in};
use openmis_domain::authorization::{AccessContext, Action, authorize, authorize_definition};
use sqlx::{PgConnection, PgPool};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};
pub use types::*;

pub struct RecordReader<B> {
    pool: PgPool,
    access: AccessDirectory,
    barrier: B,
    settings: ReadSettings,
}
impl<B: ReadBarrier> RecordReader<B> {
    pub fn new(
        pool: PgPool,
        access: AccessDirectory,
        barrier: B,
        settings: ReadSettings,
    ) -> Result<Self, ReadError> {
        if !(1..=256).contains(&settings.max_page_size)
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
    /// Check a queued status target without reading a result payload. As with
    /// detail, authorize the record and its dependencies on both sides of
    /// permit acquisition. This does not grant permission to return any data.
    pub async fn check_visibility(
        &self,
        actor: &str,
        now: i64,
        kind: RecordKind,
        id: &str,
    ) -> Result<(), ReadError> {
        tokio::time::timeout(self.settings.deadline, async {
            let prepared = self.select_detail(actor, now, kind, id).await?;
            let permit = self.barrier.enter(prepared.resources.clone()).await?;
            let current = self.select(actor, now, kind, Some(id), None).await?;
            prepared.verify(&current)?;
            self.barrier.finish(permit).await
        })
        .await
        .map_err(|_| ReadError::Unavailable)?
    }
    pub async fn detail(
        &self,
        actor: &str,
        now: i64,
        kind: RecordKind,
        id: &str,
    ) -> Result<CanonicalRecord, ReadError> {
        tokio::time::timeout(self.settings.deadline, async {
            let prepared = self.select_detail(actor, now, kind, id).await?;
            let permit = self.barrier.enter(prepared.resources.clone()).await?;
            let mut rows = self.load(actor, now, &prepared, &permit).await?;
            self.barrier.finish(permit).await?;
            rows.pop().ok_or(ReadError::NotFound)
        })
        .await
        .map_err(|_| ReadError::Unavailable)?
    }
    async fn select_detail(
        &self,
        actor: &str,
        now: i64,
        kind: RecordKind,
        id: &str,
    ) -> Result<Selection, ReadError> {
        validate_id(actor)?;
        validate_id(id)?;
        match self.select(actor, now, kind, Some(id), None).await {
            Err(ReadError::NotFound) => {}
            result => return result,
        }
        // Permanent deletion leaves no row from which to discover a record
        // permit. Missing and hidden IDs share the class-wide browse boundary.
        let context = self
            .access
            .current(actor)
            .await
            .map_err(|_| ReadError::Unavailable)?
            .ok_or(ReadError::NotFound)?;
        authorize_definition(&context, Action::Read, false, now)
            .map_err(|_| ReadError::NotFound)?;
        let permit = self
            .barrier
            .enter(vec![ACCESS_RESOURCE.into(), query_resource(kind)])
            .await?;
        let checked = self.select(actor, now, kind, Some(id), None).await;
        self.barrier.finish(permit).await?;
        match checked {
            Err(error) => Err(error),
            // A newly visible row needs its own full set of dependency permits.
            // Retry rather than return it under a negative-read permit.
            Ok(_) => Err(ReadError::Unavailable),
        }
    }
    pub async fn list(
        &self,
        actor: &str,
        now: i64,
        kind: RecordKind,
        browse: Browse,
    ) -> Result<RecordPage, ReadError> {
        validate_id(actor)?;
        if browse.limit == 0
            || browse.limit > self.settings.max_page_size
            || browse
                .after
                .as_ref()
                .is_some_and(|c| c.kind != kind || c.principal != actor || c.after < 0)
        {
            return Err(ReadError::Invalid);
        }
        tokio::time::timeout(self.settings.deadline, async {
            let prepared = self.select(actor, now, kind, None, Some(&browse)).await?;
            let permit = self.barrier.enter(prepared.resources.clone()).await?;
            let revision = self.barrier.cursor_revision(&permit).to_owned();
            if browse
                .after
                .as_ref()
                .is_some_and(|c| c.revision != revision)
            {
                return Err(ReadError::StaleCursor);
            }
            let items = self.load(actor, now, &prepared, &permit).await?;
            let next = if prepared.more {
                Some(Cursor {
                    after: prepared
                        .heads
                        .last()
                        .ok_or(ReadError::Unavailable)?
                        .technical_id,
                    kind,
                    principal: actor.into(),
                    revision: revision.clone(),
                })
            } else {
                None
            };
            self.barrier.finish(permit).await?;
            Ok(RecordPage {
                items,
                next,
                revision,
            })
        })
        .await
        .map_err(|_| ReadError::Unavailable)?
    }
    async fn context(
        &self,
        connection: &mut PgConnection,
        actor: &str,
        now: i64,
    ) -> Result<AccessContext, ReadError> {
        let context = self
            .access
            .current_in(connection, actor)
            .await
            .map_err(|_| ReadError::Unavailable)?
            .ok_or(ReadError::NotFound)?;
        authorize_definition(&context, Action::Read, false, now)
            .map_err(|_| ReadError::NotFound)?;
        Ok(context)
    }
    async fn select(
        &self,
        actor: &str,
        now: i64,
        kind: RecordKind,
        id: Option<&str>,
        browse: Option<&Browse>,
    ) -> Result<Selection, ReadError> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|_| ReadError::Unavailable)?;
        query::snapshot(&mut tx).await?;
        let context = self.context(&mut tx, actor, now).await?;
        let selection = self
            .select_in(&mut tx, &context, now, kind, id, browse)
            .await?;
        tx.commit().await.map_err(|_| ReadError::Unavailable)?;
        Ok(selection)
    }
    async fn select_in(
        &self,
        connection: &mut PgConnection,
        context: &AccessContext,
        now: i64,
        kind: RecordKind,
        id: Option<&str>,
        browse: Option<&Browse>,
    ) -> Result<Selection, ReadError> {
        let heads = match id {
            Some(id) => vec![
                query::head(connection, kind, id)
                    .await?
                    .filter(|h| authorize(context, Action::Read, &h.scope, now).is_ok())
                    .ok_or(ReadError::NotFound)?,
            ],
            None => {
                query::after(
                    connection,
                    kind,
                    browse.and_then(|b| b.after.as_ref()).map_or(0, |c| c.after),
                    self.settings.max_scan + 1,
                )
                .await?
            }
        };
        let mut selection = Selection {
            kind,
            heads: Vec::new(),
            resources: vec![ACCESS_RESOURCE.into(), DEFINITION_RESOURCE.into()],
            more: false,
            id: id.map(str::to_owned),
            browse: browse.cloned(),
        };
        if browse.is_some() {
            selection.resources.push(query_resource(kind));
        }
        for (index, head) in heads.into_iter().enumerate() {
            if browse.is_some() && index >= self.settings.max_scan as usize {
                return Err(ReadError::Capacity);
            }
            if authorize(context, Action::Read, &head.scope, now).is_err() {
                continue;
            }
            let (dependencies, _) =
                match visible_dependencies(connection, &head, context, now).await {
                    Ok(value) => value,
                    Err(ReadError::NotFound) if id.is_none() => continue,
                    Err(error) => return Err(error),
                };
            let resources: Vec<_> = dependencies
                .iter()
                .map(|(kind, id)| record_resource(*kind, id))
                .collect();
            selection.resources.push(record_resource(kind, &head.id));
            if selection.resources.len().saturating_add(resources.len()) > 65_536 {
                return Err(ReadError::Capacity);
            }
            selection.resources.extend(resources);
            if browse.is_some_and(|b| selection.heads.len() >= b.limit as usize) {
                selection.more = true;
                break;
            }
            selection.heads.push(head);
        }
        selection.resources.sort();
        selection.resources.dedup();
        Ok(selection)
    }
    /// Read a result in the caller's retained native transaction. The supplied
    /// barrier must be a coordinator-owned prospective receipt barrier while
    /// writes are unpublished; ordinary public reads use detail/list instead.
    pub async fn transaction_record(
        &self,
        connection: &mut PgConnection,
        actor: &str,
        kind: RecordKind,
        id: &str,
    ) -> Result<CanonicalRecord, ReadError> {
        validate_id(actor)?;
        validate_id(id)?;
        tokio::time::timeout(self.settings.deadline, async {
            let now: i64 =
                sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
                    .fetch_one(&mut *connection)
                    .await
                    .map_err(|_| ReadError::Unavailable)?;
            let context = self.context(connection, actor, now).await?;
            let selection = self
                .select_in(connection, &context, now, kind, Some(id), None)
                .await?;
            let permit = self.barrier.enter(selection.resources.clone()).await?;
            let mut rows = self
                .load_in(connection, actor, now, &selection, &permit)
                .await?;
            self.barrier.finish(permit).await?;
            rows.pop().ok_or(ReadError::NotFound)
        })
        .await
        .map_err(|_| ReadError::Unavailable)?
    }
    async fn load(
        &self,
        actor: &str,
        now: i64,
        selection: &Selection,
        permit: &B::Permit,
    ) -> Result<Vec<CanonicalRecord>, ReadError> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|_| ReadError::Unavailable)?;
        query::snapshot(&mut tx).await?;
        let result = self.load_in(&mut tx, actor, now, selection, permit).await?;
        tx.commit().await.map_err(|_| ReadError::Unavailable)?;
        Ok(result)
    }
    async fn load_in(
        &self,
        connection: &mut PgConnection,
        actor: &str,
        now: i64,
        selection: &Selection,
        permit: &B::Permit,
    ) -> Result<Vec<CanonicalRecord>, ReadError> {
        let context = self.context(connection, actor, now).await?;
        // Selection before admission is authorization-only. Re-run it in the
        // protected snapshot so a change between selection and permit acquisition
        // cannot omit records or expose a stale continuation.
        let current = self
            .select_in(
                &mut *connection,
                &context,
                now,
                selection.kind,
                selection.id.as_deref(),
                selection.browse.as_ref(),
            )
            .await?;
        selection.verify(&current)?;
        let expected: BTreeSet<_> = selection.resources.iter().cloned().collect();
        let mut definitions = BTreeMap::new();
        let mut bytes = 0_usize;
        let mut result = Vec::new();
        for selected in &selection.heads {
            let head = query::head(&mut *connection, selection.kind, &selected.id)
                .await?
                .ok_or(ReadError::NotFound)?;
            if head.technical_id != selected.technical_id
                || authorize(&context, Action::Read, &head.scope, now).is_err()
            {
                return Err(ReadError::NotFound);
            }
            let mut record_resources = vec![
                ACCESS_RESOURCE.into(),
                DEFINITION_RESOURCE.into(),
                record_resource(selection.kind, &head.id),
            ];
            let (dependencies, hidden_references) =
                visible_dependencies(connection, &head, &context, now).await?;
            for (kind, id) in dependencies {
                if !expected.contains(&record_resource(kind, &id)) {
                    return Err(ReadError::Unavailable);
                }
                let target = query::head(&mut *connection, kind, &id)
                    .await?
                    .ok_or(ReadError::NotFound)?;
                if authorize(&context, Action::Read, &target.scope, now).is_err() {
                    return Err(ReadError::NotFound);
                }
                record_resources.push(record_resource(kind, &id));
            }
            bytes = bytes
                .checked_add(query::native_bytes(&mut *connection, &head).await?)
                .ok_or(ReadError::Capacity)?;
            if bytes > self.settings.max_native_bytes {
                return Err(ReadError::Capacity);
            }
            let mut record = query::record(&mut *connection, &head).await?;
            redaction::record(&mut record, &hidden_references);
            if let (Some(kind), Some(code)) = (selection.kind.metadata_kind(), head.type_code) {
                let revision = if let Some(revision) = definitions.get(&code) {
                    revision
                } else {
                    bytes = bytes
                        .checked_add(
                            query::definition_bytes(&mut *connection, selection.kind, &code)
                                .await?,
                        )
                        .ok_or(ReadError::Capacity)?;
                    if bytes > self.settings.max_native_bytes {
                        return Err(ReadError::Capacity);
                    }
                    let definition = entity_type_in(&mut *connection, kind, &code)
                        .await
                        .map_err(|_| ReadError::Unavailable)?
                        .ok_or(ReadError::Unavailable)?;
                    definitions.insert(code.clone(), definition.entity.revision);
                    definitions.get(&code).ok_or(ReadError::Unavailable)?
                };
                record.add_revision(revision);
            }
            record_resources.sort();
            record_resources.dedup();
            record.add_revision(&self.barrier.record_revision(permit, &record_resources)?);
            result.push(record);
        }
        Ok(result)
    }
}
async fn visible_dependencies(
    connection: &mut PgConnection,
    head: &query::Head,
    context: &AccessContext,
    now: i64,
) -> Result<(Vec<(RecordKind, String)>, BTreeSet<String>), ReadError> {
    let structural: BTreeSet<_> = query::structural_dependencies(connection, head)
        .await?
        .into_iter()
        .collect();
    let mut all = structural.clone();
    all.extend(query::property_dependencies(connection, head).await?);
    let mut visible = Vec::new();
    let mut hidden = BTreeSet::new();
    for (kind, id) in all {
        let target = query::head(connection, kind, &id).await?;
        if target
            .as_ref()
            .is_some_and(|target| authorize(context, Action::Read, &target.scope, now).is_ok())
        {
            visible.push((kind, id));
        } else if structural.contains(&(kind, id.clone())) {
            return Err(ReadError::NotFound);
        } else {
            hidden.insert(id);
        }
    }
    Ok((visible, hidden))
}
struct Selection {
    kind: RecordKind,
    heads: Vec<query::Head>,
    resources: Vec<String>,
    more: bool,
    id: Option<String>,
    browse: Option<Browse>,
}
impl Selection {
    fn verify(&self, current: &Self) -> Result<(), ReadError> {
        if current.resources != self.resources
            || current.more != self.more
            || current
                .heads
                .iter()
                .map(|h| h.technical_id)
                .ne(self.heads.iter().map(|h| h.technical_id))
        {
            return Err(ReadError::Unavailable);
        }
        Ok(())
    }
}
fn validate_id(value: &str) -> Result<(), ReadError> {
    if value.is_empty() || value.len() > 1024 || value.contains('\0') {
        Err(ReadError::Invalid)
    } else {
        Ok(())
    }
}
