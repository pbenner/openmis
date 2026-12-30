//! Bounded native directory reads under the shared access publication boundary.
//! Person profiles use native read rights; groups, membership and role assignment
//! inspection require an administrator role, as observed on the pinned Java API.
mod query;
use super::{
    access::AccessDirectory,
    access_mutations::{AccessKind, AccessRecord, get_in},
    records::{ACCESS_RESOURCE, ReadBarrier, ReadSettings},
};
use openmis_domain::authorization::{
    AccessContext, Action, Resource, Role, authorize, valid_grant,
};
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, PgPool};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessReadError {
    Invalid,
    NotFound,
    Forbidden,
    Unavailable,
    Capacity,
    StaleCursor,
}
impl std::fmt::Display for AccessReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Native access read: {self:?}")
    }
}
impl std::error::Error for AccessReadError {}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AccessQuery {
    pub kind: AccessKind,
    pub group_id: Option<String>,
    pub subject_id: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AccessCursor {
    actor: String,
    query: AccessQuery,
    after: i64,
    revision: String,
}
pub struct AccessBrowse {
    pub limit: u32,
    pub after: Option<AccessCursor>,
}
pub struct AccessPage {
    pub items: Vec<AccessRecord>,
    pub next: Option<AccessCursor>,
    pub revision: String,
}
pub struct AccessReader<B> {
    pool: PgPool,
    access: AccessDirectory,
    barrier: B,
    settings: ReadSettings,
}

/// Native directory administration is global inspection, not a grant to change
/// another scope. Mutation validation separately checks the actual grant scope.
pub fn directory_administrator(context: &AccessContext, now: i64) -> bool {
    context.identity.valid_at(now)
        && context
            .grants
            .iter()
            .any(|g| g.role == Role::Admin && valid_grant(g))
}
pub fn authorize_directory(
    context: &AccessContext,
    now: i64,
    kind: AccessKind,
) -> Result<(), AccessReadError> {
    if kind == AccessKind::Identity {
        authorize(
            context,
            Action::Read,
            &Resource {
                space_id: None,
                project_id: None,
                is_internal: false,
            },
            now,
        )
        .map_err(|_| AccessReadError::Forbidden)
    } else if directory_administrator(context, now) {
        Ok(())
    } else {
        Err(AccessReadError::Forbidden)
    }
}
fn id(value: &str) -> Result<(), AccessReadError> {
    if value.is_empty() || value.len() > 512 || value.contains('\0') {
        Err(AccessReadError::Invalid)
    } else {
        Ok(())
    }
}
impl<B: ReadBarrier> AccessReader<B> {
    pub async fn admit(
        &self,
        actor: &str,
        now: i64,
        command: &super::access_mutations::AccessCommand,
    ) -> Result<Resource, super::mutations::MutationError> {
        use super::mutations::MutationError;
        tokio::time::timeout(self.settings.deadline, async {
            let permit = self
                .barrier
                .enter(vec![ACCESS_RESOURCE.into()])
                .await
                .map_err(|_| MutationError::Unavailable)?;
            let mut tx = self
                .transaction()
                .await
                .map_err(|_| MutationError::Unavailable)?;
            let scope =
                super::access_mutations::authorize_in(&mut tx, &self.access, actor, command, now)
                    .await?;
            tx.commit().await.map_err(|_| MutationError::Unavailable)?;
            self.barrier
                .finish(permit)
                .await
                .map_err(|_| MutationError::Unavailable)?;
            Ok(scope)
        })
        .await
        .map_err(|_| MutationError::Unavailable)?
    }
    pub fn new(
        pool: PgPool,
        access: AccessDirectory,
        barrier: B,
        settings: ReadSettings,
    ) -> Result<Self, AccessReadError> {
        if !(1..=256).contains(&settings.max_page_size)
            || settings.max_scan < settings.max_page_size
            || settings.max_scan > 65536
            || !(1024..=67_108_864).contains(&settings.max_native_bytes)
            || settings.deadline.is_zero()
            || settings.deadline > Duration::from_secs(60)
        {
            return Err(AccessReadError::Invalid);
        }
        Ok(Self {
            pool,
            access,
            barrier,
            settings,
        })
    }
    async fn context(
        &self,
        c: &mut PgConnection,
        actor: &str,
        now: i64,
        kind: AccessKind,
    ) -> Result<(), AccessReadError> {
        let context = self
            .access
            .current_in(c, actor)
            .await
            .map_err(|_| AccessReadError::Unavailable)?
            .ok_or(AccessReadError::Forbidden)?;
        authorize_directory(&context, now, kind)
    }
    async fn transaction(&self) -> Result<sqlx::Transaction<'_, sqlx::Postgres>, AccessReadError> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|_| AccessReadError::Unavailable)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .execute(&mut *tx)
            .await
            .map_err(|_| AccessReadError::Unavailable)?;
        Ok(tx)
    }
    async fn record(
        &self,
        c: &mut PgConnection,
        kind: AccessKind,
        value: &str,
    ) -> Result<AccessRecord, AccessReadError> {
        query::budget(c, kind, value, self.settings.max_native_bytes).await?;
        let record = get_in(c, kind, value)
            .await
            .map_err(|_| AccessReadError::Unavailable)?
            .ok_or(AccessReadError::NotFound)?;
        if record.value.to_string().len() > self.settings.max_native_bytes {
            return Err(AccessReadError::Capacity);
        }
        Ok(record)
    }
    pub async fn detail(
        &self,
        actor: &str,
        now: i64,
        kind: AccessKind,
        value: &str,
    ) -> Result<AccessRecord, AccessReadError> {
        id(actor)?;
        id(value)?;
        tokio::time::timeout(self.settings.deadline, async {
            let permit = self
                .barrier
                .enter(vec![ACCESS_RESOURCE.into()])
                .await
                .map_err(|_| AccessReadError::Unavailable)?;
            let mut tx = self.transaction().await?;
            self.context(&mut tx, actor, now, kind).await?;
            let result = self.record(&mut tx, kind, value).await;
            tx.commit()
                .await
                .map_err(|_| AccessReadError::Unavailable)?;
            self.barrier
                .finish(permit)
                .await
                .map_err(|_| AccessReadError::Unavailable)?;
            result
        })
        .await
        .map_err(|_| AccessReadError::Unavailable)?
    }
    pub async fn list(
        &self,
        actor: &str,
        now: i64,
        query: AccessQuery,
        browse: AccessBrowse,
    ) -> Result<AccessPage, AccessReadError> {
        id(actor)?;
        if browse.limit == 0
            || browse.limit > self.settings.max_page_size
            || (query.kind == AccessKind::Membership) != query.group_id.is_some()
            || query.kind != AccessKind::Grant && query.subject_id.is_some()
        {
            return Err(AccessReadError::Invalid);
        }
        for value in [query.group_id.as_deref(), query.subject_id.as_deref()]
            .into_iter()
            .flatten()
        {
            id(value)?;
        }
        if browse
            .after
            .as_ref()
            .is_some_and(|c| c.actor != actor || c.query != query || c.after < 0)
        {
            return Err(AccessReadError::Invalid);
        }
        tokio::time::timeout(self.settings.deadline, async {
            let permit = self
                .barrier
                .enter(vec![ACCESS_RESOURCE.into()])
                .await
                .map_err(|_| AccessReadError::Unavailable)?;
            let revision = self.barrier.cursor_revision(&permit).to_owned();
            if browse
                .after
                .as_ref()
                .is_some_and(|c| c.revision != revision)
            {
                return Err(AccessReadError::StaleCursor);
            }
            let mut tx = self.transaction().await?;
            self.context(&mut tx, actor, now, query.kind).await?;
            let rows = query::identifiers(
                &mut tx,
                &query,
                browse.after.as_ref().map_or(0, |c| c.after),
                browse.limit + 1,
            )
            .await?;
            let more = rows.len() > browse.limit as usize;
            let mut items = Vec::new();
            let mut bytes = 0;
            let mut after = 0;
            for (key, value) in rows.into_iter().take(browse.limit as usize) {
                let record = self.record(&mut tx, query.kind, &value).await?;
                bytes += record.value.to_string().len();
                if bytes > self.settings.max_native_bytes {
                    return Err(AccessReadError::Capacity);
                }
                items.push(record);
                after = key;
            }
            tx.commit()
                .await
                .map_err(|_| AccessReadError::Unavailable)?;
            self.barrier
                .finish(permit)
                .await
                .map_err(|_| AccessReadError::Unavailable)?;
            let next = more.then(|| AccessCursor {
                actor: actor.into(),
                query,
                after,
                revision: revision.clone(),
            });
            Ok(AccessPage {
                items,
                next,
                revision,
            })
        })
        .await
        .map_err(|_| AccessReadError::Unavailable)?
    }
}
