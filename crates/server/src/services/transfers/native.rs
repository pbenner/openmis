//! Read-only native admission shared by upload creation and chunk staging.
mod datasets;
mod visibility;
use super::*;
use crate::services::{
    files::{AfsReadServices, ResolvedFile},
    process_guidance::ProcessGuidance,
};
use openmis_compatibility::openbis_7_0::{
    access::AccessDirectory,
    afs::{AfsOwnerWriter, Area, UploadOwner, classify},
    mutations::{MutationError, NativeMutationRules},
    records::ReadBarrier,
    storage::{NativeLocation, StorageError, StoreBindings},
};
use openmis_contracts::values::Nullable;
use openmis_coordination::publication::Publication;
use openmis_domain::{
    entities::mutations::RecordClass,
    files::{LogicalPath, Owner as FileOwner},
};
use sqlx::{PgConnection, PgPool};
use std::sync::Arc;

#[derive(Clone)]
pub struct DatasetIncoming {
    pub datastore: String,
    pub store_uuid: String,
    pub share: String,
    pub bindings: StoreBindings,
    pub rules: NativeMutationRules,
}
pub struct NativeTransferDependencies {
    pub control: ControlStore,
    /// Deployment must supply its restricted native read pool.
    pub pool: PgPool,
    pub access: AccessDirectory,
    pub publication: Publication,
    pub reads: Arc<AfsReadServices>,
    pub afs: Arc<AfsOwnerWriter>,
    pub datasets: DatasetIncoming,
    pub guidance: Option<ProcessGuidance>,
}
pub struct NativeTransferAccess {
    deps: NativeTransferDependencies,
    dataset_resource: String,
}
impl NativeTransferAccess {
    pub fn new(deps: NativeTransferDependencies) -> Result<Self, Error> {
        let d = &deps.datasets;
        // Validate the configured placement without allocating a public dataset.
        let location = openmis_compatibility::openbis_7_0::afs::initial_location(
            &d.store_uuid,
            "placement-validation",
        )
        .map_err(|_| Error::Invalid)?;
        let resolved = d
            .bindings
            .resolve(NativeLocation {
                store_code: &d.datastore,
                store_uuid: &d.store_uuid,
                share: &d.share,
                dataset: "placement-validation",
                location: &location,
            })
            .map_err(|_| Error::Invalid)?;
        Ok(Self {
            deps,
            dataset_resource: resolved.resource,
        })
    }
    async fn transaction(&self) -> Result<sqlx::Transaction<'_, sqlx::Postgres>, Error> {
        let mut tx = self
            .deps
            .pool
            .begin()
            .await
            .map_err(|_| Error::Unavailable)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .execute(&mut *tx)
            .await
            .map_err(|_| Error::Unavailable)?;
        Ok(tx)
    }
    async fn owner(&self, actor: &str, now: i64, owner: &FileOwner) -> Result<UploadOwner, Error> {
        let mut tx = self.transaction().await?;
        let observed = UploadOwner::read_in(&mut tx, &self.deps.access, actor, now, owner)
            .await
            .map_err(native_error)?;
        tx.commit().await.map_err(|_| Error::Unavailable)?;
        Ok(observed)
    }
    async fn selected(
        &self,
        actor: &str,
        now: i64,
        id: &str,
        directory: bool,
    ) -> Result<ResolvedFile, Error> {
        let selected = self
            .deps
            .reads
            .resolve(actor, now, id)
            .await
            .map_err(storage_error)?;
        let path = LogicalPath::parse(&selected.entry.binding.logical_path)
            .map_err(|_| Error::Precondition)?;
        if selected.entry.version.is_directory() != directory
            || classify(&path).map_err(|_| Error::Precondition)? != Area::Active
        {
            return Err(Error::Precondition);
        }
        Ok(selected)
    }
}
impl TransferAccess for NativeTransferAccess {
    async fn check_visibility(
        &self,
        actor: &str,
        transfer: &Transfer,
        now: i64,
    ) -> Result<(), Error> {
        let owner = stored_owner(&transfer.owner)?;
        // Only a Boolean permission check crosses this transfer's own barrier.
        // Status exposes no canonical contents or unpublished resource IDs.
        let check = || async {
            match self.owner(actor, now, &owner).await {
                Ok(_) => Ok(true),
                Err(Error::NotFound) => Ok(false),
                Err(_) => Err(openmis_coordination::management::ManagementError::Unavailable),
            }
        };
        let visible = if let Some(id) = &transfer.operation_id {
            self.deps.control.authorize_receipt_access(id, check).await
        } else {
            self.deps.control.authorize_management(check).await
        }
        .map_err(|_| Error::Unavailable)?;
        if visible {
            self.published_visible(actor, transfer, now).await
        } else {
            Err(Error::NotFound)
        }
    }
    async fn authorize(
        &self,
        actor: &str,
        target: &dto::TransferTarget,
        now: i64,
    ) -> Result<AuthorizedTarget, Error> {
        let (owner, selection) = match target {
            dto::TransferTarget::EntityFiles { owner, parent_id } => {
                let selected = match parent_id {
                    Nullable::Null => None,
                    Nullable::Value(id) => Some(self.selected(actor, now, &id.0, true).await?),
                };
                (wire_owner(owner)?, selected)
            }
            dto::TransferTarget::EntityFileReplacement {
                file_id,
                expected_revision,
            } => {
                let selected = self.selected(actor, now, &file_id.0, false).await?;
                if selected.entry.revision != expected_revision.0 {
                    return Err(Error::Precondition);
                }
                (
                    stored_owner(&Owner {
                        kind: selected.entry.binding.owner.kind.clone(),
                        id: selected.entry.binding.owner.id.clone(),
                    })?,
                    Some(selected),
                )
            }
            dto::TransferTarget::DatasetRegistration { owner, .. } => (wire_owner(owner)?, None),
        };
        let reference = Owner {
            kind: match owner.kind {
                RecordClass::Object => "objects",
                RecordClass::Collection => "collections",
                _ => return Err(Error::Invalid),
            }
            .into(),
            id: owner.id.clone(),
        };
        if selection.as_ref().is_some_and(|s| {
            s.entry.binding.owner.kind != reference.kind || s.entry.binding.owner.id != reference.id
        }) {
            return Err(Error::Precondition);
        }
        let before = self.owner(actor, now, &owner).await?;
        let permit = self
            .deps
            .publication
            .enter(before.publication_scopes())
            .await
            .map_err(read_error)?;
        let mut tx = self.transaction().await?;
        let observed = UploadOwner::read_in(&mut tx, &self.deps.access, actor, now, &owner)
            .await
            .map_err(native_error)?;
        let resource = if matches!(target, dto::TransferTarget::DatasetRegistration { .. }) {
            self.dataset_in(&mut tx, actor, now, target, &observed)
                .await?;
            self.dataset_resource.clone()
        } else {
            let location = self
                .deps
                .afs
                .observe_upload_in(&mut tx, &observed)
                .await
                .map_err(native_error)?;
            if selection
                .as_ref()
                .is_some_and(|s| s.entry.binding.resource != location.resource)
            {
                return Err(Error::Precondition);
            }
            location.resource
        };
        tx.commit().await.map_err(|_| Error::Unavailable)?;
        if let Some(selected) = selection {
            let after = self
                .deps
                .reads
                .resolve(actor, now, &selected.entry.binding.id)
                .await
                .map_err(storage_error)?;
            if after.entry.revision != selected.entry.revision {
                return Err(Error::Precondition);
            }
        }
        self.deps
            .publication
            .finish(permit)
            .await
            .map_err(read_error)?;
        Ok(AuthorizedTarget {
            owner: reference,
            resource,
        })
    }
}
fn wire_owner(owner: &dto::EntityRef) -> Result<FileOwner, Error> {
    Ok(FileOwner {
        kind: match owner.kind {
            dto::EntityKind::Objects => RecordClass::Object,
            dto::EntityKind::Collections => RecordClass::Collection,
            _ => return Err(Error::Invalid),
        },
        id: owner.id.0.clone(),
    })
}
fn stored_owner(owner: &Owner) -> Result<FileOwner, Error> {
    Ok(FileOwner {
        kind: match owner.kind.as_str() {
            "objects" => RecordClass::Object,
            "collections" => RecordClass::Collection,
            _ => return Err(Error::Invalid),
        },
        id: owner.id.clone(),
    })
}
fn native_error(error: MutationError) -> Error {
    match error {
        MutationError::NotFound | MutationError::Forbidden => Error::NotFound,
        MutationError::Unavailable => Error::Unavailable,
        MutationError::Busy => Error::Capacity,
        MutationError::Invalid => Error::Invalid,
        _ => Error::Precondition,
    }
}
fn storage_error(error: StorageError) -> Error {
    match error {
        StorageError::NotFound => Error::NotFound,
        StorageError::Capacity => Error::Capacity,
        _ => Error::Unavailable,
    }
}
fn read_error(error: openmis_compatibility::openbis_7_0::records::ReadError) -> Error {
    use openmis_compatibility::openbis_7_0::records::ReadError;
    match error {
        ReadError::NotFound => Error::NotFound,
        ReadError::Capacity => Error::Capacity,
        _ => Error::Unavailable,
    }
}
