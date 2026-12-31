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
        let scopes = read_scopes(&owner.id, &heads, location.as_ref());
        Ok(Some(AfsOwnerObservation {
            owner: owner.clone(),
            scope: head.scope,
            location,
            revision,
            publication_scopes: scopes,
        }))
    }
}
fn read_scopes(
    owner_id: &str,
    heads: &[query::Head],
    location: Option<&CommittedLocation>,
) -> Vec<String> {
    let mut scopes = vec![ACCESS_RESOURCE.into(), DEFINITION_RESOURCE.into()];
    // This lookup follows a named owner and its containing collection. All
    // object mutations affecting that placement publish the exact object
    // resource below. The object search domain also changes on unrelated
    // notes edits, which must not invalidate an in-flight file listing.
    // Retain placement and dataset checks even before first registration.
    for kind in [
        RecordKind::Spaces,
        RecordKind::Projects,
        RecordKind::Collections,
        RecordKind::Datasets,
    ] {
        scopes.push(query_resource(kind));
    }
    scopes.push(record_resource(RecordKind::Datasets, owner_id));
    for head in heads {
        scopes.push(record_resource(head.kind, &head.id));
    }
    if let Some(location) = location {
        scopes.push(storage_resource(&location.resource));
    }
    scopes.sort();
    scopes.dedup();
    scopes
}
fn failure(error: MutationError) -> StorageError {
    match error {
        MutationError::Invalid => StorageError::InvalidConfiguration,
        MutationError::NotFound | MutationError::Forbidden => StorageError::NotFound,
        MutationError::Unsupported | MutationError::Protected => StorageError::Unsupported,
        _ => StorageError::Unavailable,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_reads_track_named_owners_without_blocking_unrelated_object_edits() {
        let head = |kind, id: &str| query::Head {
            kind,
            id: id.into(),
            technical_id: 1,
            scope: Resource {
                space_id: Some("1".into()),
                project_id: None,
                is_internal: false,
            },
            type_code: None,
        };
        let object = head(RecordKind::Objects, "sample");
        let collection = head(RecordKind::Collections, "collection");
        let location = CommittedLocation {
            resource: "store".into(),
            relative_directory: "one/two/sample".into(),
        };
        for heads in [
            vec![object.clone()],
            vec![object, collection.clone()],
            vec![collection],
        ] {
            let id = &heads[0].id;
            for registered in [None, Some(&location)] {
                let scopes = read_scopes(id, &heads, registered);
                assert!(scopes.windows(2).all(|pair| pair[0] < pair[1]));
                for resource in [
                    ACCESS_RESOURCE.into(),
                    DEFINITION_RESOURCE.into(),
                    query_resource(RecordKind::Spaces),
                    query_resource(RecordKind::Projects),
                    query_resource(RecordKind::Collections),
                    query_resource(RecordKind::Datasets),
                    record_resource(RecordKind::Datasets, id),
                ] {
                    assert!(scopes.contains(&resource));
                }
                for head in &heads {
                    assert!(scopes.contains(&record_resource(head.kind, &head.id)));
                }
                assert_eq!(
                    scopes.contains(&storage_resource("store")),
                    registered.is_some()
                );
                for unrelated in [
                    query_resource(RecordKind::Objects),
                    record_resource(RecordKind::Objects, "another"),
                ] {
                    assert!(!scopes.contains(&unrelated), "{unrelated}");
                }
            }
        }
    }
}
