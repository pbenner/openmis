//! Authorized native file reads. All supplied capabilities are tied to the same
//! publication permit; no bytes escape until the final ownership/version check.
use super::{
    AuxiliaryCatalog, CommittedLocation, FileBrowse, FileCursor, FileEntry, FilePage, IndexedFile,
    NativeDownload, NativeFiles, NativeLocation, StorageAvailability, StorageError, StoreBindings,
    layout::relative, storage_resource,
};
use crate::openbis_7_0::{
    access::AccessDirectory,
    datasets::dataset_in,
    properties::combine_revision,
    records::{
        self, ReadBarrier, ReadSettings, RecordKind, query, query_resource, record_resource,
    },
};
use openmis_domain::{
    authorization::{Action, authorize, authorize_definition},
    entities::dataset::{ArchivingStatus, Dataset, Storage},
};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use std::{collections::BTreeMap, time::Duration};

pub struct StorageReader<B, F> {
    pool: PgPool,
    access: AccessDirectory,
    barrier: B,
    files: F,
    bindings: StoreBindings,
    pathinfo: Option<AuxiliaryCatalog>,
    settings: ReadSettings,
}
#[derive(Debug, PartialEq, Eq)]
struct Snapshot {
    dataset: Option<Dataset>,
    location: Option<CommittedLocation>,
}
impl<B: ReadBarrier, F: NativeFiles<B::Permit>> StorageReader<B, F> {
    pub fn new(
        pool: PgPool,
        access: AccessDirectory,
        barrier: B,
        files: F,
        bindings: StoreBindings,
        pathinfo: Option<AuxiliaryCatalog>,
        settings: ReadSettings,
    ) -> Result<Self, StorageError> {
        if !(1..=256).contains(&settings.max_page_size)
            || settings.max_scan < settings.max_page_size
            || settings.max_scan > 65536
            || !(1024..=67_108_864).contains(&settings.max_native_bytes)
            || settings.deadline.is_zero()
            || settings.deadline > Duration::from_secs(60)
        {
            return Err(StorageError::InvalidConfiguration);
        }
        Ok(Self {
            pool,
            access,
            barrier,
            files,
            bindings,
            pathinfo,
            settings,
        })
    }
    pub async fn list(
        &self,
        actor: &str,
        now: i64,
        id: &str,
        browse: FileBrowse,
    ) -> Result<FilePage, StorageError> {
        identifiers(actor, id)?;
        if browse.limit == 0
            || browse.limit > self.settings.max_page_size
            || browse
                .after
                .as_ref()
                .is_some_and(|c| c.principal != actor || c.dataset != id)
        {
            return Err(StorageError::InvalidConfiguration);
        }
        tokio::time::timeout(self.settings.deadline, async {
            let before = self.snapshot(actor, now, id).await?;
            let permit = self.barrier.enter(self.resources(id, &before)).await?;
            let indexed = self.index(&before).await?;
            let mut inventory = None;
            if let Some(location) = &before.location {
                inventory = Some(
                    self.files
                        .inventory(
                            &permit,
                            location,
                            self.settings.max_scan,
                            self.settings.max_native_bytes,
                        )
                        .await?,
                );
            }
            let after = self.snapshot(actor, now, id).await?;
            if before != after || indexed != self.index(&after).await? {
                return Err(StorageError::Unavailable);
            }
            if let Some(location) = &after.location
                && inventory.as_ref()
                    != Some(
                        &self
                            .files
                            .inventory(
                                &permit,
                                location,
                                self.settings.max_scan,
                                self.settings.max_native_bytes,
                            )
                            .await?,
                    )
            {
                return Err(StorageError::Unavailable);
            }
            let native = format!(
                "{:x}",
                Sha256::digest(format!("{after:?}{inventory:?}{indexed:?}").as_bytes())
            );
            let revision = combine_revision(self.barrier.revision(&permit), &native);
            let entries = merge(inventory.as_deref(), indexed.as_deref())?;
            self.barrier.finish(permit).await?;
            let dataset = after.dataset.ok_or(StorageError::NotFound)?;
            if browse
                .after
                .as_ref()
                .is_some_and(|c| c.revision != revision)
            {
                return Err(StorageError::StaleCursor);
            }
            let mut items: Vec<_> = entries
                .into_iter()
                .filter(|e| !dataset.afs_data || !afs_hidden(&e.path))
                .filter(|e| browse.after.as_ref().is_none_or(|c| e.path > c.after))
                .collect();
            let more = items.len() > browse.limit as usize;
            items.truncate(browse.limit as usize);
            let next = if more {
                Some(FileCursor {
                    principal: actor.into(),
                    dataset: id.into(),
                    after: items.last().ok_or(StorageError::Unavailable)?.path.clone(),
                    revision: revision.clone(),
                })
            } else {
                None
            };
            let external_references = match &dataset.storage {
                Storage::Linked(c) => c.clone(),
                _ => vec![],
            };
            Ok(FilePage {
                items,
                next,
                revision,
                availability: availability(&dataset.storage),
                native_storage: dataset.storage,
                external_references,
                index_available: indexed.is_some(),
            })
        })
        .await
        .map_err(|_| StorageError::Unavailable)?
    }
    /// Recheck current canonical authorization and dataset availability between
    /// stream chunks without reopening the pinned inode or inventing a new version.
    pub async fn check_download(
        &self,
        actor: &str,
        now: i64,
        id: &str,
    ) -> Result<(), StorageError> {
        identifiers(actor, id)?;
        tokio::time::timeout(self.settings.deadline, async {
            let before = self.snapshot(actor, now, id).await?;
            let permit = self.barrier.enter(self.resources(id, &before)).await?;
            let after = self.snapshot(actor, now, id).await?;
            if before != after {
                return Err(StorageError::Unavailable);
            }
            self.barrier.finish(permit).await?;
            if after.dataset.is_none() {
                return Err(StorageError::NotFound);
            }
            if after.location.is_none() {
                return Err(StorageError::Unavailable);
            }
            Ok(())
        })
        .await
        .map_err(|_| StorageError::Unavailable)?
    }
    pub async fn download(
        &self,
        actor: &str,
        now: i64,
        id: &str,
        path: &str,
    ) -> Result<F::Download, StorageError> {
        identifiers(actor, id)?;
        relative(path, false)?;
        tokio::time::timeout(self.settings.deadline, async {
            let before = self.snapshot(actor, now, id).await?;
            let permit = self.barrier.enter(self.resources(id, &before)).await?;
            let indexed = self.index(&before).await?;
            let hidden = before
                .dataset
                .as_ref()
                .is_some_and(|d| d.afs_data && afs_hidden(path));
            let download = match &before.location {
                Some(location) if !hidden => Some(self.files.pin(&permit, location, path).await?),
                _ => None,
            };
            let after = self.snapshot(actor, now, id).await?;
            if before != after || indexed != self.index(&after).await? {
                return Err(StorageError::Unavailable);
            }
            if let (Some(download), Some(indexed)) = (&download, &indexed) {
                let entry = indexed
                    .iter()
                    .find(|f| f.path == path)
                    .ok_or(StorageError::Unavailable)?;
                if entry.directory || entry.size.is_some_and(|s| s != download.len()) {
                    return Err(StorageError::Unavailable);
                }
            }
            self.barrier.finish(permit).await?;
            if after.dataset.is_none() || hidden {
                return Err(StorageError::NotFound);
            }
            download.ok_or(StorageError::Unavailable)
        })
        .await
        .map_err(|_| StorageError::Unavailable)?
    }
    fn resources(&self, id: &str, snapshot: &Snapshot) -> Vec<String> {
        // Owner scope and lifecycle changes are covered even on a negative read.
        let mut resources = vec![
            records::ACCESS_RESOURCE.into(),
            records::DEFINITION_RESOURCE.into(),
            query_resource(RecordKind::Datasets),
            query_resource(RecordKind::Objects),
            query_resource(RecordKind::Collections),
            query_resource(RecordKind::Projects),
        ];
        if snapshot.dataset.is_some() {
            resources.push(record_resource(RecordKind::Datasets, id));
        }
        if let Some(location) = &snapshot.location {
            resources.push(storage_resource(&location.resource));
        }
        if self.pathinfo.is_some() {
            resources.push("native:pathinfo".into());
        }
        resources
    }
    async fn index(&self, snapshot: &Snapshot) -> Result<Option<Vec<IndexedFile>>, StorageError> {
        let Some(dataset) = &snapshot.dataset else {
            return Ok(None);
        };
        let (Some(catalog), Storage::Physical(storage)) = (&self.pathinfo, &dataset.storage) else {
            return Ok(None);
        };
        if dataset.afs_data {
            return Ok(None);
        }
        match catalog
            .files(
                &dataset.id,
                &storage.location,
                self.settings.max_scan,
                self.settings.max_native_bytes,
            )
            .await
        {
            Ok(rows) => Ok(Some(rows)),
            Err(StorageError::NotFound) => Ok(None),
            Err(e) => Err(e),
        }
    }
    async fn snapshot(&self, actor: &str, now: i64, id: &str) -> Result<Snapshot, StorageError> {
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|_| StorageError::Unavailable)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .execute(&mut *tx)
            .await
            .map_err(|_| StorageError::Unavailable)?;
        let context = self
            .access
            .current_in(&mut tx, actor)
            .await
            .map_err(|_| StorageError::Unavailable)?
            .ok_or(StorageError::NotFound)?;
        authorize_definition(&context, Action::Read, false, now)
            .map_err(|_| StorageError::NotFound)?;
        let head = query::head(&mut tx, RecordKind::Datasets, id)
            .await?
            .filter(|h| authorize(&context, Action::Read, &h.scope, now).is_ok());
        let dataset = if let Some(head) = &head {
            if query::native_bytes(&mut tx, head).await? > self.settings.max_native_bytes {
                return Err(StorageError::Capacity);
            }
            dataset_in(&mut tx, id)
                .await
                .map_err(|_| StorageError::Unavailable)?
                .map(|r| r.entity)
                .filter(|d| d.deletion.deletion_id.is_none())
        } else {
            None
        };
        let location = match dataset.as_ref() {
            Some(d) if availability(&d.storage) == StorageAvailability::Available => {
                let Storage::Physical(p) = &d.storage else {
                    return Err(StorageError::Unsupported);
                };
                if p.locator_type != "RELATIVE_LOCATION" || p.storage_format != "PROPRIETARY" {
                    return Err(StorageError::Unsupported);
                }
                Some(self.bindings.resolve(NativeLocation {
                    store_code: &d.data_store.code,
                    store_uuid: &d.data_store.uuid,
                    share: p.share_id.as_deref().ok_or(StorageError::Unsupported)?,
                    dataset: &d.id,
                    location: &p.location,
                })?)
            }
            _ => None,
        };
        tx.commit().await.map_err(|_| StorageError::Unavailable)?;
        Ok(Snapshot { dataset, location })
    }
}
// Native IOUtils.isAfsHiddenFile checks each component for exactly ".afs".
// Snapshots and trash remain visible; arbitrary dotfiles are not suppressed.
fn afs_hidden(path: &str) -> bool {
    path.split('/').any(|p| p == ".afs")
}
fn identifiers(actor: &str, id: &str) -> Result<(), StorageError> {
    if [actor, id]
        .iter()
        .any(|s| s.is_empty() || s.len() > 512 || s.contains('\0'))
    {
        Err(StorageError::InvalidConfiguration)
    } else {
        Ok(())
    }
}
fn availability(storage: &Storage) -> StorageAvailability {
    match storage {
        Storage::Container => StorageAvailability::Container,
        Storage::Linked(_) => StorageAvailability::External,
        Storage::Physical(p) => match p.status {
            ArchivingStatus::Available | ArchivingStatus::Locked => StorageAvailability::Available,
            ArchivingStatus::Archived => StorageAvailability::Archived,
            _ => StorageAvailability::Unavailable,
        },
    }
}
fn merge(
    files: Option<&[super::NativeFile]>,
    indexed: Option<&[IndexedFile]>,
) -> Result<Vec<FileEntry>, StorageError> {
    let index: BTreeMap<_, _> = indexed
        .unwrap_or_default()
        .iter()
        .map(|f| (f.path.as_str(), f))
        .collect();
    if let Some(files) = files {
        if indexed.is_some()
            && (files.len() != index.len()
                || files.iter().any(|f| {
                    index.get(f.path.as_str()).is_none_or(|i| {
                        i.directory != f.directory
                            || (!f.directory && i.size.is_some_and(|s| s != f.size))
                    })
                }))
        {
            return Err(StorageError::Unavailable);
        }
        Ok(files
            .iter()
            .map(|f| {
                let i = index.get(f.path.as_str());
                FileEntry {
                    path: f.path.clone(),
                    directory: f.directory,
                    size: Some(if f.directory { 0 } else { f.size }),
                    modified_unix_micros: f.modified_unix_micros,
                    crc32: i.and_then(|i| i.crc32),
                    checksum: i.and_then(|i| i.checksum.clone()),
                }
            })
            .collect())
    } else {
        Ok(index
            .values()
            .map(|f| FileEntry {
                path: f.path.clone(),
                directory: f.directory,
                size: if f.directory { Some(0) } else { f.size },
                modified_unix_micros: f.modified_unix_micros,
                crc32: f.crc32,
                checksum: f.checksum.clone(),
            })
            .collect())
    }
}
