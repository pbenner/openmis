//! Complete storage assembly. A service cannot omit a registered root or create
//! nested aliases that would bypass another participant's path reservations.
use super::{StorageError, StorageObserver, StorageParticipant, StorageSettings};
use crate::control::ControlStore;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

pub struct StorageInventory {
    participants: BTreeMap<String, StorageParticipant>,
}
impl StorageInventory {
    pub async fn open(
        store: ControlStore,
        settings: Vec<StorageSettings>,
        observer: Option<Arc<dyn StorageObserver>>,
    ) -> Result<Self, StorageError> {
        if settings.len() > 256 {
            return Err(StorageError::Invalid);
        }
        let names: BTreeSet<_> = settings.iter().map(|s| s.resource.clone()).collect();
        if names.len() != settings.len() {
            return Err(StorageError::Invalid);
        }
        let registered: Vec<String> = sqlx::query_scalar(
            "SELECT resource FROM openmis_control.storage_binding ORDER BY resource",
        )
        .fetch_all(&store.pool)
        .await
        .map_err(|_| StorageError::Unavailable)?;
        if registered.iter().any(|r| !names.contains(r)) {
            return Err(StorageError::Invalid);
        }
        let paths: Vec<_> = settings
            .iter()
            .flat_map(|s| {
                [
                    s.committed_root.clone(),
                    s.state_root.clone(),
                    s.staging_root.clone(),
                ]
            })
            .collect();
        tokio::task::spawn_blocking(move || {
            let mut selected = Vec::new();
            for path in paths {
                if !path.is_absolute() {
                    return Err(StorageError::Invalid);
                }
                let path = path.canonicalize().map_err(|_| StorageError::Unavailable)?;
                if selected
                    .iter()
                    .any(|old: &std::path::PathBuf| old.starts_with(&path) || path.starts_with(old))
                {
                    return Err(StorageError::UnsafePath);
                }
                selected.push(path);
            }
            Ok(())
        })
        .await
        .map_err(|_| StorageError::Unavailable)??;
        let mut participants = BTreeMap::new();
        for config in settings {
            participants.insert(
                config.resource.clone(),
                StorageParticipant::open(store.clone(), config, observer.clone()).await?,
            );
        }
        Ok(Self { participants })
    }
    pub fn resources(&self) -> impl Iterator<Item = &str> {
        self.participants.keys().map(String::as_str)
    }
    pub fn get(&self, resource: &str) -> Option<&StorageParticipant> {
        self.participants.get(resource)
    }
    pub(crate) fn matches_epoch(&self, epoch: i64) -> bool {
        self.participants
            .values()
            .all(|p| p.inner.settings.epoch == epoch)
    }
}
