use super::*;
use openmis_compatibility::openbis_7_0::{
    afs::{AfsIncoming, AfsOwnerWriter, operations::Limits},
    mutations::NativeMutationRules,
    records::ReadSettings,
    storage::{ShareBinding, StoreBinding},
};
use openmis_coordination::{
    coordinator::{Coordinator, CoordinatorLimits},
    operation::OperationLimits,
    participant::PgInventory,
    storage_participant::{StorageInventory, StorageSettings},
};
use openmis_server::services::{
    files::{
        AfsCatalog, AfsCatalogSettings, AfsReadServices, AfsStager, AfsStagingSettings,
        AuxiliaryParticipant,
    },
    native::{MessagesSettings, NativeServices, NativeSettings},
    transfer_publication::{
        AfsTransferDependencies, AfsTransferServices, AfsTransferSettings, PathinfoSettings,
    },
};
use std::{sync::atomic::AtomicBool, time::Duration};

pub struct Environment {
    pub f: model_fixture::Fixture,
    pub aux: Vec<fixture::Auxiliary>,
    pub storage: StorageSettings,
    pub driver: openmis_coordination::storage_participant::StorageParticipant,
    pub owner: String,
    pub reads: Arc<AfsReadServices>,
    pub worker: AfsTransferServices,
    pub file_worker: openmis_server::services::file_mutations::FileMutationServices,
    pub coordinator: Arc<Coordinator>,
    pub stop: Arc<AtomicBool>,
}
impl Environment {
    pub async fn new() -> Self {
        Self::with_clock(Arc::new(|| 1002)).await
    }
    pub async fn with_clock(clock: Arc<dyn Fn() -> i64 + Send + Sync>) -> Self {
        Self::with_limits(clock, 1048576).await
    }
    pub async fn with_limits(
        clock: Arc<dyn Fn() -> i64 + Send + Sync>,
        max_file_bytes: u64,
    ) -> Self {
        let f = model_fixture::fixture().await;
        let mut aux = fixture::auxiliary().await;
        let mut storage = fixture::storage(&f).await;
        storage.max_file_bytes = max_file_bytes;
        let inventory = StorageInventory::open(f.store.clone(), vec![storage.clone()], None)
            .await
            .unwrap();
        let driver = inventory.get("afs-storage").unwrap().clone();
        let owner:String=sqlx::query_scalar("SELECT s.perm_id FROM samples_all s JOIN sample_types t ON t.id=s.saty_id WHERE s.space_id IS NOT NULL AND s.expe_id IS NULL AND s.del_id IS NULL AND NOT s.frozen AND NOT t.is_managed_internally AND s.immutable_data_timestamp IS NULL AND NOT EXISTS(SELECT 1 FROM data_all d WHERE d.code=s.perm_id) ORDER BY s.id LIMIT 1").fetch_one(&f.native).await.unwrap();
        let uuid: String = sqlx::query_scalar("SELECT uuid FROM data_stores WHERE code='AFS'")
            .fetch_one(&f.native)
            .await
            .unwrap();
        let bindings = StoreBindings::new(vec![StoreBinding {
            code: "AFS".into(),
            uuid: uuid.clone(),
            shares: vec![ShareBinding {
                id: "1".into(),
                resource: "afs-storage".into(),
                relative_prefix: "share ü".into(),
            }],
        }])
        .unwrap();
        let reads = Arc::new(reads::services(&f, bindings.clone(), &storage).await);
        let rules = NativeMutationRules::from_native_settings(Some(true), Some(".*"));
        let catalog = Arc::new(
            AfsCatalog::new(
                AfsCatalogSettings {
                    main_resource: "model-native".into(),
                    messages: AuxiliaryParticipant {
                        resource: "afs-messages".into(),
                        identity: aux[0].identity.clone(),
                    },
                    pathinfo: AuxiliaryParticipant {
                        resource: "afs-pathinfo".into(),
                        identity: aux[1].identity.clone(),
                    },
                },
                AfsOwnerWriter::new(
                    f.access.clone(),
                    bindings,
                    AfsIncoming {
                        store_code: "AFS".into(),
                        store_uuid: uuid,
                        share: "1".into(),
                    },
                )
                .unwrap()
                .with_native_rules(rules.clone()),
                f.access.clone(),
            )
            .unwrap(),
        );
        let stager = Arc::new(
            AfsStager::new(
                reads.clone(),
                catalog.clone(),
                f.access.clone(),
                vec![driver.clone()],
                AfsStagingSettings {
                    plan: Limits {
                        max_entries: 64,
                        max_steps: 32,
                    },
                    max_inventory_bytes: 65536,
                    max_concurrent: 2,
                },
            )
            .unwrap(),
        );
        let native = NativeServices::new(
            f.native.clone(),
            f.access.clone(),
            f.publication.clone(),
            NativeSettings {
                main_resource: "model-native".into(),
                messages: Some(MessagesSettings {
                    resource: "afs-messages".into(),
                    identity: aux[0].identity.clone(),
                    pool: aux[0].pool.clone(),
                }),
                default_datastore: Some("AFS".into()),
                rules,
                reads: ReadSettings {
                    max_page_size: 100,
                    max_scan: 4096,
                    max_native_bytes: 8_388_608,
                    deadline: Duration::from_secs(10),
                },
            },
        )
        .unwrap();
        let deps = AfsTransferDependencies {
            control: f.store.clone(),
            native,
            catalog,
            reads: reads.clone(),
            stager,
            storage: driver.clone(),
        };
        let settings = AfsTransferSettings {
            pathinfo: PathinfoSettings {
                resource: "afs-pathinfo".into(),
                identity: aux[1].identity.clone(),
                pool: aux[1].pool.clone(),
            },
            max_concurrent_staging: 2,
            staging_deadline: Duration::from_secs(30),
        };
        let file_worker = openmis_server::services::file_mutations::FileMutationServices::new(
            deps.clone(),
            settings.clone(),
            clock.clone(),
            Arc::new(|at| {
                chrono::DateTime::from_timestamp_millis(at)
                    .map(|d| d.format("%Y_%m_%d_%H_%M_%S_%3f").to_string())
                    .ok_or(openmis_domain::files::Error::InvalidVersion)
            }),
        )
        .await
        .unwrap();
        let worker = AfsTransferServices::new(deps, settings, clock)
            .await
            .unwrap();
        let mut databases = vec![f.native_participant()];
        databases.extend(aux.iter_mut().map(|a| a.settings.take().unwrap()));
        let stop = Arc::new(AtomicBool::new(false));
        let coordinator = Coordinator::open(
            f.store.clone(),
            1,
            PgInventory::connect(databases).await.unwrap(),
            inventory,
            CoordinatorLimits {
                operations: OperationLimits {
                    max_pending: 64,
                    max_request_bytes: 65536,
                    max_targets: 64,
                },
                max_active: 2,
                max_result_bytes: 65536,
            },
            Some(Arc::new(work::Stop(stop.clone()))),
        )
        .await
        .unwrap();
        Self {
            f,
            aux,
            storage,
            driver,
            owner,
            reads,
            worker,
            file_worker,
            coordinator: Arc::new(coordinator),
            stop,
        }
    }
    pub async fn close(self) {
        let Self {
            f,
            aux,
            worker,
            file_worker,
            coordinator,
            reads,
            ..
        } = self;
        drop(coordinator);
        drop(worker);
        drop(file_worker);
        drop(reads);
        for a in aux {
            a.pool.close().await;
        }
        f.close().await;
    }
}
