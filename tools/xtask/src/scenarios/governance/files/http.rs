use super::*;
use openmis_compatibility::openbis_7_0::{
    records::index::IndexSource,
    storage::{AuxiliaryCatalog, StorageReader},
};
use openmis_server::{
    http::ServiceState,
    search::{
        SearchServices,
        projection::{ProjectionReader, ProjectionWorker},
    },
    services::{
        dataset_files::DatasetFileServices, entity_files::EntityFileServices,
        file_submissions::FileSubmissionServices, records::RecordServices,
        snapshots::SnapshotServices, transfers::TransferHttpServices,
    },
};

impl Services {
    pub async fn attach(
        self,
        context: &Context,
        core: &Core,
        state: &mut Arc<ServiceState>,
        records: Arc<RecordServices>,
        background_projection: bool,
    ) -> Result<Option<tokio::task::JoinHandle<()>>, String> {
        let pathinfo = AuxiliaryCatalog::new(
            self.worker_settings.pathinfo.pool.clone(),
            self.worker_settings.pathinfo.identity.clone(),
        )
        .await
        .map_err(|_| "Native pathinfo reader rejected")?;
        let reader = StorageReader::new(
            context.native.clone(),
            context.access.clone(),
            context.publication.clone(),
            self.committed,
            self.bindings,
            Some(pathinfo),
            context.read_settings(),
        )
        .map_err(|_| "Native dataset reader rejected")?;
        ServiceState::attach_dataset_files(
            state,
            DatasetFileServices::new(reader, context.store.clone(), 2)
                .map_err(|_| "Dataset HTTP settings rejected")?,
        )?;
        ServiceState::attach_entity_files(
            state,
            EntityFileServices::new(context.store.clone(), self.reads.clone(), 8)
                .map_err(|_| "File HTTP settings rejected")?,
        )?;
        ServiceState::attach_snapshots(
            state,
            SnapshotServices::new(context.store.clone(), self.reads.clone(), 8, DEADLINE)
                .map_err(|_| "Snapshot HTTP settings rejected")?,
        )?;
        ServiceState::attach_file_queue(
            state,
            context.queue.clone(),
            FileSubmissionServices::new(context.store.clone(), self.reads, 8, DEADLINE)
                .map_err(|_| "File queue settings rejected")?,
        )?;
        ServiceState::attach_transfers(
            state,
            Arc::new(TransferHttpServices::new(self.chunks)),
            context.queue.clone(),
        )?;
        let reader = ProjectionReader::new(
            context.store.clone(),
            context.publication.clone(),
            context.access.clone(),
            records,
            65_536,
            64 * 1024 * 1024,
            DEADLINE,
        )
        .map_err(|_| "Search projection reader rejected")?;
        ServiceState::attach_search(
            state,
            SearchServices::new(context.store.clone(), core.installation.clone(), reader)
                .map_err(|_| "Search HTTP settings rejected")?,
        )?;
        if !background_projection {
            return Ok(None);
        }
        let worker = context.search_worker()?;
        Ok(Some(tokio::spawn(async move {
            loop {
                // Readiness stays unavailable/rebuilding if a bounded tick cannot
                // finish. No harness response substitutes for a failed projection.
                if worker.tick().await.is_err() {
                    eprintln!("File fixture search projection tick unavailable");
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        })))
    }
}
impl Context {
    pub fn search_worker(&self) -> Result<ProjectionWorker, String> {
        ProjectionWorker::new(
            self.store.clone(),
            IndexSource::new(
                self.native.clone(),
                self.publication.clone(),
                64 * 1024 * 1024,
                DEADLINE,
            )
            .map_err(|_| "Search source rejected")?,
            128,
            120,
        )
        .map_err(|_| "Search projection worker rejected".into())
    }
}
