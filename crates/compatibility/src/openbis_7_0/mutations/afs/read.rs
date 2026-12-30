//! Catalog observations for authorized file reads and pre-staging. These carry
//! no write capability and are not, by themselves, a publication read permit.
use super::{AfsAccess, MutationError, catalog};
use crate::openbis_7_0::{
    access::AccessDirectory,
    records::{
        ACCESS_RESOURCE, DEFINITION_RESOURCE, RecordKind, query, query_resource, record_resource,
    },
    storage::{CommittedLocation, StorageError, StoreBindings, storage_resource},
};
use openmis_domain::{
    authorization::{Action, Resource, authorize, authorize_definition},
    entities::mutations::RecordClass,
    files::Owner,
};
use sha2::{Digest, Sha256};
use sqlx::{PgConnection, PgPool};
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AfsOwnerObservation {
    pub owner: Owner,
    pub scope: Resource,
    /// None means an authorized owner without a FILES dataset, not a missing or
    /// inaccessible owner. Reading must never register that dataset implicitly.
    pub location: Option<CommittedLocation>,
    pub revision: String,
    pub publication_scopes: Vec<String>,
}
pub struct AfsOwnerReader {
    pool: PgPool,
    access: AccessDirectory,
    bindings: StoreBindings,
    max_native_bytes: usize,
    deadline: Duration,
}
impl AfsOwnerReader {
    pub fn new(
        pool: PgPool,
        access: AccessDirectory,
        bindings: StoreBindings,
        max_native_bytes: usize,
        deadline: Duration,
    ) -> Result<Self, StorageError> {
        if !(1024..=67_108_864).contains(&max_native_bytes)
            || deadline.is_zero()
            || deadline > Duration::from_secs(60)
        {
            return Err(StorageError::InvalidConfiguration);
        }
        Ok(Self {
            pool,
            access,
            bindings,
            max_native_bytes,
            deadline,
        })
    }
    /// Missing, deleted and hidden owners all return None. Callers must compare
    /// observations around filesystem/control reads under a publication permit;
    /// a returned observation grants neither download nor mutation permission.
    pub async fn observe(
        &self,
        actor: &str,
        now: i64,
        owner: &Owner,
    ) -> Result<Option<AfsOwnerObservation>, StorageError> {
        owner
            .validate()
            .map_err(|_| StorageError::InvalidConfiguration)?;
        let kind = match owner.kind {
            RecordClass::Object => RecordKind::Objects,
            RecordClass::Collection => RecordKind::Collections,
            _ => return Err(StorageError::Unsupported),
        };
        if actor.is_empty() || actor.len() > 512 || actor.chars().any(char::is_control) {
            return Err(StorageError::InvalidConfiguration);
        }
        tokio::time::timeout(self.deadline, async {
            let mut tx = self
                .pool
                .begin()
                .await
                .map_err(|_| StorageError::Unavailable)?;
            sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
                .execute(&mut *tx)
                .await
                .map_err(|_| StorageError::Unavailable)?;
            let result = self.observe_in(&mut tx, actor, now, owner, kind).await?;
            tx.commit().await.map_err(|_| StorageError::Unavailable)?;
            Ok(result)
        })
        .await
        .map_err(|_| StorageError::Unavailable)?
    }
    async fn observe_in(
        &self,
        c: &mut PgConnection,
        actor: &str,
        now: i64,
        owner: &Owner,
        kind: RecordKind,
    ) -> Result<Option<AfsOwnerObservation>, StorageError> {
        let Some(context) = self
            .access
            .current_in(c, actor)
            .await
            .map_err(|_| StorageError::Unavailable)?
        else {
            return Ok(None);
        };
        if authorize_definition(&context, Action::Read, false, now).is_err() {
            return Ok(None);
        }
        let Some(head) = query::head(c, kind, &owner.id)
            .await?
            .filter(|h| authorize(&context, Action::Read, &h.scope, now).is_ok())
        else {
            return Ok(None);
        };
        match catalog::access(c, &head, AfsAccess::Read).await {
            Ok(()) => {}
            Err(MutationError::NotFound) => return Ok(None),
            Err(e) => return Err(failure(e)),
        }
        let mut heads = vec![head.clone()];
        if kind == RecordKind::Objects
            && let Some(id) = catalog::collection(c, head.technical_id)
                .await
                .map_err(failure)?
        {
            let Some(collection) = query::head(c, RecordKind::Collections, &id)
                .await?
                .filter(|h| authorize(&context, Action::Read, &h.scope, now).is_ok())
            else {
                return Ok(None);
            };
            match catalog::access(c, &collection, AfsAccess::Read).await {
                Ok(()) => {}
                Err(MutationError::NotFound) => return Ok(None),
                Err(e) => return Err(failure(e)),
            }
            heads.push(collection);
        }
        // Check before decoding native properties, content copies or annotations.
        if let Some(dataset) = query::head(c, RecordKind::Datasets, &owner.id).await?
            && query::native_bytes(c, &dataset).await? > self.max_native_bytes
        {
            return Err(StorageError::Capacity);
        }
        let location = catalog::read_existing(c, &head, &heads, &self.bindings)
            .await
            .map_err(failure)?;
        // Match the retained writer's lock order for a comparable pre-staging
        // stamp, including an object's containing collection.
        heads.sort_by(|a, b| (&a.kind, &a.id).cmp(&(&b.kind, &b.id)));
        let state = (
            catalog::owners(c, &heads).await.map_err(failure)?,
            catalog::snapshot(c, &owner.id).await.map_err(failure)?,
        );
        let bytes = serde_json::to_vec(&state).map_err(|_| StorageError::Unavailable)?;
        if bytes.len() > self.max_native_bytes {
            return Err(StorageError::Capacity);
        }
        let revision = format!("{:x}", Sha256::digest(&bytes));
        let mut scopes = vec![ACCESS_RESOURCE.into(), DEFINITION_RESOURCE.into()];
        // Include query domains even for an owner without FILES, so first
        // registration and placement/permission changes invalidate empty reads.
        for kind in [
            RecordKind::Spaces,
            RecordKind::Projects,
            RecordKind::Collections,
            RecordKind::Objects,
            RecordKind::Datasets,
        ] {
            scopes.push(query_resource(kind));
        }
        scopes.push(record_resource(RecordKind::Datasets, &owner.id));
        for head in heads {
            scopes.push(record_resource(head.kind, &head.id));
        }
        if let Some(location) = &location {
            scopes.push(storage_resource(&location.resource));
        }
        scopes.sort();
        scopes.dedup();
        Ok(Some(AfsOwnerObservation {
            owner: owner.clone(),
            scope: head.scope,
            location,
            revision,
            publication_scopes: scopes,
        }))
    }
}
fn failure(error: MutationError) -> StorageError {
    match error {
        MutationError::Invalid => StorageError::InvalidConfiguration,
        MutationError::NotFound | MutationError::Forbidden => StorageError::NotFound,
        MutationError::Unsupported | MutationError::Protected => StorageError::Unsupported,
        _ => StorageError::Unavailable,
    }
}
