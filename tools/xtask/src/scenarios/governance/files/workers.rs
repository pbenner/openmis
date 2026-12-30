use super::*;
mod recovery;
use openmis_coordination::coordinator::Coordinator;
use openmis_server::services::{
    file_mutations::{FileMutationDispatcher, FileMutationServices},
    transfer_publication::{
        AfsTransferServices, DatasetTransferServices, DatasetTransferSettings, TransferDispatcher,
    },
};
impl Services {
    async fn file_worker(&self) -> Result<FileMutationServices, String> {
        FileMutationServices::new(
            self.dependencies.clone(),
            self.worker_settings.clone(),
            self.clock.clone(),
            Arc::new(|at| {
                chrono::DateTime::from_timestamp_millis(at)
                    .map(|d| d.format("%Y_%m_%d_%H_%M_%S_%3f").to_string())
                    .ok_or(openmis_domain::files::Error::InvalidVersion)
            }),
        )
        .await
        .map_err(|_| "File mutation worker rejected".into())
    }
    pub async fn file_dispatcher(
        &self,
        context: &Context,
        coordinator: Arc<Coordinator>,
    ) -> Result<FileMutationDispatcher, String> {
        let services = self.file_worker().await?;
        FileMutationDispatcher::new(
            context.store.clone(),
            coordinator,
            context.publication.clone(),
            vec![services],
        )
        .map_err(|_| "File dispatcher rejected".into())
    }
    pub async fn transfer_dispatcher(
        &self,
        context: &Context,
        coordinator: Arc<Coordinator>,
    ) -> Result<TransferDispatcher<NativeTransferAccess>, String> {
        let afs = self.afs_worker().await?;
        let dataset = self.dataset_worker(context).await?;
        TransferDispatcher::new(
            context.store.clone(),
            coordinator,
            context.publication.clone(),
            self.chunks.clone(),
            vec![dataset],
            vec![afs],
        )
        .map_err(|_| "Transfer dispatcher rejected".into())
    }
    async fn afs_worker(&self) -> Result<AfsTransferServices, String> {
        AfsTransferServices::new(
            self.dependencies.clone(),
            self.worker_settings.clone(),
            self.clock.clone(),
        )
        .await
        .map_err(|_| "AFS transfer worker rejected".into())
    }
    async fn dataset_worker(&self, context: &Context) -> Result<DatasetTransferServices, String> {
        DatasetTransferServices::new(
            context.store.clone(),
            self.dependencies.native.clone(),
            DatasetTransferSettings {
                pathinfo: self.worker_settings.pathinfo.clone(),
                bindings: self.bindings.clone(),
                datastore: self.incoming.code.clone(),
                store_uuid: self.incoming.uuid.clone(),
                share: self.incoming.share.clone(),
                max_tree_entries: 16_384,
                max_tree_bytes: INVENTORY_BYTES,
                max_concurrent_staging: 2,
                staging_deadline: Duration::from_secs(3600),
            },
            self.dependencies.storage.clone(),
            self.clock.clone(),
        )
        .await
        .map_err(|_| "Dataset transfer worker rejected".into())
    }
}
