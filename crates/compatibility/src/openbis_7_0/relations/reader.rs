use super::{NativeRelationKey, RelationBrowse, RelationCursor, RelationPage, query};
use crate::openbis_7_0::{
    access::AccessDirectory,
    properties::combine_revision,
    records::{
        self, ACCESS_RESOURCE, DEFINITION_RESOURCE, ReadBarrier, ReadError, ReadSettings,
        RecordKind, query_resource, record_resource,
    },
};
use openmis_domain::{
    authorization::{AccessContext, Action, authorize, authorize_definition},
    relations::{Endpoint, Relation},
};
use sqlx::{PgConnection, PgPool};
use std::time::Duration;

pub struct RelationReader<B> {
    pool: PgPool,
    access: AccessDirectory,
    barrier: B,
    settings: ReadSettings,
}
#[derive(Debug, PartialEq, Eq)]
struct Selection {
    rows: Vec<query::RowData>,
    resources: Vec<String>,
    more: bool,
}
impl<B: ReadBarrier> RelationReader<B> {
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
    pub async fn detail(&self, actor: &str, now: i64, id: &str) -> Result<Relation, ReadError> {
        validate_id(actor)?;
        let key = NativeRelationKey::parse(id)?;
        tokio::time::timeout(self.settings.deadline, async {
            let selected = self.select(actor, now, None, None, Some(key)).await?;
            let permit = self.barrier.enter(selected.resources.clone()).await?;
            let mut rows = self
                .load(actor, now, None, None, Some(key), &selected, &permit)
                .await?;
            self.barrier.finish(permit).await?;
            rows.pop().ok_or(ReadError::NotFound)
        })
        .await
        .map_err(|_| ReadError::Unavailable)?
    }
    pub async fn list(
        &self,
        actor: &str,
        now: i64,
        root: &Endpoint,
        browse: RelationBrowse,
    ) -> Result<RelationPage, ReadError> {
        validate_id(actor)?;
        validate_id(&root.id)?;
        if browse.limit == 0
            || browse.limit > self.settings.max_page_size
            || browse.after.as_ref().is_some_and(|c| {
                c.principal != actor
                    || c.root != *root
                    || c.direction != browse.direction
                    || c.kind != browse.kind
            })
        {
            return Err(ReadError::Invalid);
        }
        tokio::time::timeout(self.settings.deadline, async {
            let selected = self
                .select(actor, now, Some(root), Some(&browse), None)
                .await?;
            let permit = self.barrier.enter(selected.resources.clone()).await?;
            let revision = self.barrier.cursor_revision(&permit).to_owned();
            if browse
                .after
                .as_ref()
                .is_some_and(|c| c.revision != revision)
            {
                return Err(ReadError::StaleCursor);
            }
            let items = self
                .load(
                    actor,
                    now,
                    Some(root),
                    Some(&browse),
                    None,
                    &selected,
                    &permit,
                )
                .await?;
            let next = if selected.more {
                Some(RelationCursor {
                    after: selected.rows.last().ok_or(ReadError::Unavailable)?.key,
                    root: root.clone(),
                    direction: browse.direction,
                    kind: browse.kind,
                    principal: actor.into(),
                    revision: revision.clone(),
                })
            } else {
                None
            };
            self.barrier.finish(permit).await?;
            Ok(RelationPage {
                items,
                next,
                revision,
            })
        })
        .await
        .map_err(|_| ReadError::Unavailable)?
    }
    async fn select(
        &self,
        actor: &str,
        now: i64,
        root: Option<&Endpoint>,
        browse: Option<&RelationBrowse>,
        key: Option<NativeRelationKey>,
    ) -> Result<Selection, ReadError> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|_| ReadError::Unavailable)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .execute(&mut *tx)
            .await
            .map_err(|_| ReadError::Unavailable)?;
        let selected = self
            .select_in(&mut tx, actor, now, root, browse, key)
            .await?;
        tx.commit().await.map_err(|_| ReadError::Unavailable)?;
        Ok(selected)
    }
    async fn select_in(
        &self,
        connection: &mut PgConnection,
        actor: &str,
        now: i64,
        root: Option<&Endpoint>,
        browse: Option<&RelationBrowse>,
        key: Option<NativeRelationKey>,
    ) -> Result<Selection, ReadError> {
        let context = self
            .access
            .current_in(connection, actor)
            .await
            .map_err(|_| ReadError::Unavailable)?
            .ok_or(ReadError::NotFound)?;
        authorize_definition(&context, Action::Read, false, now)
            .map_err(|_| ReadError::NotFound)?;
        let mut selected = Selection {
            rows: Vec::new(),
            resources: vec![ACCESS_RESOURCE.into(), DEFINITION_RESOURCE.into()],
            more: false,
        };
        if let Some(root) = root {
            if !visible(connection, &context, now, root).await? {
                return Err(ReadError::NotFound);
            }
            selected.resources.push(resource(root));
            // Property updates already publish these query domains. Include all
            // owners so incoming-reference cursors also observe their changes.
            selected.resources.extend(
                [
                    RecordKind::Collections,
                    RecordKind::Objects,
                    RecordKind::Datasets,
                ]
                .into_iter()
                .map(query_resource),
            );
        }
        let candidates = query::rows(
            connection,
            root,
            browse,
            key,
            if key.is_some() {
                1
            } else {
                self.settings.max_scan + 1
            },
        )
        .await?;
        let mut bytes = 0_usize;
        for (index, row) in candidates.into_iter().enumerate() {
            if index >= self.settings.max_scan as usize {
                return Err(ReadError::Capacity);
            }
            if !visible(connection, &context, now, &row.edge.source).await?
                || !visible(connection, &context, now, &row.edge.target).await?
            {
                continue;
            }
            bytes = bytes.checked_add(row.bytes).ok_or(ReadError::Capacity)?;
            if bytes > self.settings.max_native_bytes {
                return Err(ReadError::Capacity);
            }
            selected
                .resources
                .extend([resource(&row.edge.source), resource(&row.edge.target)]);
            if browse.is_some_and(|b| selected.rows.len() >= b.limit as usize) {
                selected.more = true;
                break;
            }
            selected.rows.push(row);
        }
        if key.is_some() && selected.rows.is_empty() {
            return Err(ReadError::NotFound);
        }
        selected.resources.sort();
        selected.resources.dedup();
        Ok(selected)
    }
    /// A coordinator-only receipt read in its retained native transaction.
    /// The supplied barrier controls access to the unpublished version.
    pub async fn transaction_relation(
        &self,
        connection: &mut PgConnection,
        actor: &str,
        id: &str,
    ) -> Result<Relation, ReadError> {
        validate_id(actor)?;
        let key = NativeRelationKey::parse(id)?;
        tokio::time::timeout(self.settings.deadline, async {
            let now: i64 =
                sqlx::query_scalar("SELECT extract(epoch FROM clock_timestamp())::bigint")
                    .fetch_one(&mut *connection)
                    .await
                    .map_err(|_| ReadError::Unavailable)?;
            let mut selected = self
                .select_in(connection, actor, now, None, None, Some(key))
                .await?;
            let permit = self.barrier.enter(selected.resources.clone()).await?;
            let row = selected.rows.pop().ok_or(ReadError::NotFound)?;
            let publication = self.barrier.record_revision(&permit, &selected.resources)?;
            let result = Relation {
                id: row.key.encode()?,
                revision: combine_revision(&row.revision, &publication),
                edge: row.edge,
            };
            self.barrier.finish(permit).await?;
            Ok(result)
        })
        .await
        .map_err(|_| ReadError::Unavailable)?
    }
    #[allow(clippy::too_many_arguments)]
    async fn load(
        &self,
        actor: &str,
        now: i64,
        root: Option<&Endpoint>,
        browse: Option<&RelationBrowse>,
        key: Option<NativeRelationKey>,
        selected: &Selection,
        permit: &B::Permit,
    ) -> Result<Vec<Relation>, ReadError> {
        // Repeat visibility and native-state selection after publication admission.
        // The lookahead's resources participate even though its row is not returned.
        let current = self.select(actor, now, root, browse, key).await?;
        if current != *selected {
            return Err(ReadError::Unavailable);
        }
        current
            .rows
            .into_iter()
            .map(|row| {
                let mut resources = vec![
                    ACCESS_RESOURCE.into(),
                    DEFINITION_RESOURCE.into(),
                    resource(&row.edge.source),
                    resource(&row.edge.target),
                ];
                resources.sort();
                resources.dedup();
                let publication = self.barrier.record_revision(permit, &resources)?;
                Ok(Relation {
                    id: row.key.encode()?,
                    revision: combine_revision(&row.revision, &publication),
                    edge: row.edge,
                })
            })
            .collect()
    }
}
fn validate_id(id: &str) -> Result<(), ReadError> {
    if id.is_empty() || id.len() > 512 || id.contains('\0') {
        Err(ReadError::Invalid)
    } else {
        Ok(())
    }
}
fn resource(endpoint: &Endpoint) -> String {
    record_resource(query::record_kind(endpoint.kind), &endpoint.id)
}
async fn visible(
    c: &mut PgConnection,
    context: &AccessContext,
    now: i64,
    endpoint: &Endpoint,
) -> Result<bool, ReadError> {
    Ok(
        records::query::head(c, query::record_kind(endpoint.kind), &endpoint.id)
            .await?
            .is_some_and(|head| authorize(context, Action::Read, &head.scope, now).is_ok()),
    )
}
