use super::*;
use openmis_compatibility::openbis_7_0::storage::AuxiliaryKind;
use std::collections::{BTreeMap, BTreeSet};
impl DatasetTransferServices {
    pub async fn new(
        control: ControlStore,
        native: NativeServices,
        settings: DatasetTransferSettings,
        storage: StorageParticipant,
        clock: Arc<dyn Fn() -> i64 + Send + Sync>,
    ) -> Result<Self, CoordinatorError> {
        let messages = native
            .settings
            .messages
            .as_ref()
            .ok_or(CoordinatorError::Invalid)?;
        let resources = [
            &native.settings.main_resource,
            &messages.resource,
            &settings.pathinfo.resource,
            &storage.resource().to_owned(),
        ];
        let component = |s: &str| {
            !s.is_empty()
                && s.len() <= 255
                && !s.contains(['/', '\\'])
                && !s.chars().any(char::is_control)
                && !matches!(s, "." | "..")
        };
        if resources.iter().collect::<BTreeSet<_>>().len() != resources.len()
            || resources.iter().any(|r| r.is_empty() || r.len()>128 || r.chars().any(char::is_control))
            || messages.identity.kind != AuxiliaryKind::Messages
            || settings.pathinfo.identity.kind != AuxiliaryKind::PathInfo
            || !component(&settings.datastore) || !component(&settings.store_uuid) || !component(&settings.share)
            || !(3..=16_384).contains(&settings.max_tree_entries)
            // V3 retains both private and committed inventories within the
            // coordinator's 4 MiB intent limit; reserve space for other fields.
            || !(1024..=1_048_576).contains(&settings.max_tree_bytes)
            || !(1..=16).contains(&settings.max_concurrent_staging)
            || settings.staging_deadline.is_zero() || settings.staging_deadline>Duration::from_secs(86400)
        {
            return Err(CoordinatorError::Invalid);
        }
        let installation = control
            .installation()
            .await
            .map_err(|_| CoordinatorError::Unavailable)?
            .ok_or(CoordinatorError::Unavailable)?;
        if installation.id != storage.installation() || installation.epoch != storage.epoch() {
            return Err(CoordinatorError::StaleOwner);
        }
        Ok(Self {
            control,
            native,
            storage,
            clock,
            staging: Arc::new(tokio::sync::Semaphore::new(settings.max_concurrent_staging)),
            settings,
        })
    }
    /// Call before coordinator admission. This method never opens a native
    /// transaction and never exposes a public dataset identifier.
    pub async fn prepare(
        &self,
        request: OperationRequest,
        upload: VerifiedUpload,
    ) -> Result<DatasetTransferMutation, CoordinatorError> {
        let _slot = self
            .staging
            .try_acquire()
            .map_err(|_| CoordinatorError::Busy)?;
        tokio::time::timeout(
            self.settings.staging_deadline,
            Box::pin(self.prepare_inner(request, upload)),
        )
        .await
        .map_err(|_| CoordinatorError::Unavailable)?
    }
    async fn prepare_inner(
        &self,
        request: OperationRequest,
        upload: VerifiedUpload,
    ) -> Result<DatasetTransferMutation, CoordinatorError> {
        let (transfer, mut inputs) = verified::inputs(
            &self.control,
            self.storage.resource(),
            &request,
            upload,
            (self.clock)(),
        )
        .await?;
        if transfer.identity["target"]["kind"] != "dataset_registration" {
            return Err(CoordinatorError::Precondition);
        }
        let mut files = BTreeMap::new();
        for file in transfer.manifest.files() {
            let content = inputs
                .remove(&file.file_key)
                .ok_or(CoordinatorError::Invalid)?;
            // Native DSS accepts one top-level folder. Preserve the verified
            // original/payload wrapper and user relative paths exactly.
            let path = format!("original/payload/{}", file.logical_path);
            if path.chars().count() > 1000 {
                return Err(CoordinatorError::Invalid);
            }
            files.insert(path, content);
        }
        let tree = self
            .storage
            .stage_assembled_tree(
                files,
                self.settings.max_tree_entries,
                self.settings.max_tree_bytes,
            )
            .await?;
        Ok(DatasetTransferMutation {
            services: self.clone(),
            request,
            transfer,
            tree: Some(tree),
            creation: None,
            pathinfo: None,
            notification: None,
            guidance: None,
            authorization: None,
        })
    }
}
