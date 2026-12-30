//! Explicit storage broker assembly for the isolated native file scenarios.
//! Paths, identities and size limits come from private fixture bindings.
mod http;
mod maintenance;
mod workers;
use super::{
    services::Context,
    settings::{Connection, Core},
};
pub(super) use maintenance::run as maintenance;
use openmis_compatibility::openbis_7_0::{
    afs::{AfsIncoming, AfsOwnerReader, AfsOwnerWriter, operations::Limits},
    mutations::NativeMutationRules,
    storage::{AuxiliaryIdentity, AuxiliaryKind, ShareBinding, StoreBinding, StoreBindings},
};
use openmis_coordination::{
    publication::{CommittedFiles, FileReadSettings, NativeCommittedFiles},
    storage_participant::{StorageInventory, StorageObserver, StorageSettings},
};
use openmis_server::services::{
    chunks::{ChunkServices, ChunkSettings},
    files::{
        AfsCatalog, AfsCatalogSettings, AfsReadServices, AfsReadSettings, AfsStager,
        AfsStagingSettings, AfsWorkerDependencies, AfsWorkerSettings, AuxiliaryParticipant,
        PathinfoSettings,
    },
    process_guidance::ProcessGuidance,
    transfers::{
        DatasetIncoming, NativeTransferAccess, NativeTransferDependencies, TransferServices,
        TransferSettings,
    },
};
use serde::Deserialize;
use std::{
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

const DEADLINE: Duration = Duration::from_secs(60);
const INVENTORY_BYTES: usize = 1_048_576;
type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

async fn committed(context: &Context, settings: &Settings) -> Result<NativeCommittedFiles, String> {
    let files = CommittedFiles::open(
        context.store.clone(),
        FileReadSettings {
            resource: settings.resource.clone(),
            root: settings.committed_root.clone(),
            max_file_bytes: settings.max_file_bytes,
            max_open_files: 8,
            max_lifetime: Duration::from_secs(3600),
            chunk_deadline: DEADLINE,
        },
    )
    .await
    .map_err(|_| "Committed file fixture rejected")?;
    NativeCommittedFiles::new(context.publication.clone(), vec![files])
        .map_err(|_| "Committed file registry rejected".into())
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Settings {
    pub resource: String,
    pub committed_root: PathBuf,
    pub state_root: PathBuf,
    pub staging_root: PathBuf,
    pub stores: Vec<Store>,
    pub afs_datastore: String,
    pub pathinfo: Connection,
    pub pathinfo_resource: String,
    pub system_identifier: String,
    pub max_file_bytes: u64,
    pub transfer_lifetime_seconds: i64,
}
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Store {
    pub code: String,
    pub uuid: String,
    pub share: String,
    pub relative_prefix: String,
}
pub(super) struct Services {
    pub inventory: Option<StorageInventory>,
    pub reads: Arc<AfsReadServices>,
    pub committed: NativeCommittedFiles,
    pub bindings: StoreBindings,
    pub chunks: Arc<ChunkServices<NativeTransferAccess>>,
    pub dependencies: AfsWorkerDependencies,
    pub worker_settings: AfsWorkerSettings,
    pub incoming: Store,
    pub clock: Clock,
}
impl Context {
    pub async fn file_services(
        &self,
        core: &Core,
        settings: &Settings,
        base: &Path,
        observer: Option<Arc<dyn StorageObserver>>,
    ) -> Result<Services, String> {
        let records = core
            .records
            .as_ref()
            .ok_or("File fixture requires native record settings")?;
        if settings.stores.is_empty()
            || settings.stores.len() > 16
            || settings.max_file_bytes == 0
            || settings.max_file_bytes > 1 << 40
            || [
                &settings.committed_root,
                &settings.state_root,
                &settings.staging_root,
            ]
            .iter()
            .any(|p| !p.is_absolute())
        {
            return Err("Explicit bounded storage fixture bindings required".into());
        }
        let selected = settings
            .stores
            .iter()
            .filter(|s| s.code == records.default_datastore)
            .collect::<Vec<_>>();
        if selected.len() != 1 {
            return Err("One configured incoming native store required".into());
        }
        let incoming = selected[0].clone();
        let selected = settings
            .stores
            .iter()
            .filter(|s| s.code == settings.afs_datastore)
            .collect::<Vec<_>>();
        if selected.len() != 1 {
            return Err("One configured AFS store required".into());
        }
        let afs = selected[0];
        let identity = std::fs::metadata(&settings.state_root)
            .map_err(|_| "Storage fixture state is unavailable")?;
        let inventory = StorageInventory::open(
            self.store.clone(),
            vec![StorageSettings {
                resource: settings.resource.clone(),
                installation: core.installation.clone(),
                epoch: core.epoch,
                committed_root: settings.committed_root.clone(),
                state_root: settings.state_root.clone(),
                staging_root: settings.staging_root.clone(),
                max_file_bytes: settings.max_file_bytes,
                max_changes: 256,
                max_concurrency: 4,
                owner_uid: identity.uid(),
                owner_gid: identity.gid(),
                new_file_mode: 0o640,
                new_directory_mode: 0o750,
            }],
            observer,
        )
        .await
        .map_err(|e| format!("Storage fixture identity rejected: {e}"))?;
        let storage = inventory
            .get(&settings.resource)
            .ok_or("Storage participant missing")?
            .clone();
        let committed_files = committed(self, settings).await?;
        let bindings = StoreBindings::new(
            settings
                .stores
                .iter()
                .map(|s| StoreBinding {
                    code: s.code.clone(),
                    uuid: s.uuid.clone(),
                    shares: vec![ShareBinding {
                        id: s.share.clone(),
                        resource: settings.resource.clone(),
                        relative_prefix: s.relative_prefix.clone(),
                    }],
                })
                .collect(),
        )
        .map_err(|_| "Native storage fixture binding rejected")?;
        let reads = Arc::new(
            AfsReadServices::new(
                self.store.clone(),
                AfsOwnerReader::new(
                    self.native.clone(),
                    self.access.clone(),
                    bindings.clone(),
                    INVENTORY_BYTES,
                    DEADLINE,
                )
                .map_err(|_| "Native owner reader rejected")?,
                self.publication.clone(),
                committed(self, settings).await?,
                AfsReadSettings {
                    max_entries: 16_384,
                    max_bytes: INVENTORY_BYTES,
                    deadline: DEADLINE,
                },
            )
            .map_err(|_| "Native file reads rejected")?,
        );
        let rules = NativeMutationRules::from_native_settings(
            records.continuous_sample_codes,
            records.datasets_without_collection.as_deref(),
        );
        let owner_writer = || {
            AfsOwnerWriter::new(
                self.access.clone(),
                bindings.clone(),
                AfsIncoming {
                    store_code: afs.code.clone(),
                    store_uuid: afs.uuid.clone(),
                    share: afs.share.clone(),
                },
            )
            .map(|w| w.with_native_rules(rules.clone()))
            .map_err(|_| "Native file placement rejected")
        };
        let pathinfo = PathinfoSettings {
            resource: settings.pathinfo_resource.clone(),
            identity: AuxiliaryIdentity {
                kind: AuxiliaryKind::PathInfo,
                database: settings.pathinfo.database.clone(),
                system_identifier: settings.system_identifier.clone(),
            },
            pool: settings.pathinfo.pool(base, true).await?,
        };
        let catalog = Arc::new(
            AfsCatalog::new(
                AfsCatalogSettings {
                    main_resource: records.main_resource.clone(),
                    messages: AuxiliaryParticipant {
                        resource: records.messages_resource.clone(),
                        identity: AuxiliaryIdentity {
                            kind: AuxiliaryKind::Messages,
                            database: records.messages.database.clone(),
                            system_identifier: records.messages_system_identifier.clone(),
                        },
                    },
                    pathinfo: AuxiliaryParticipant {
                        resource: pathinfo.resource.clone(),
                        identity: pathinfo.identity.clone(),
                    },
                },
                owner_writer()?,
                self.access.clone(),
            )
            .map_err(|_| "Native file catalog rejected")?,
        );
        let stager = Arc::new(
            AfsStager::new(
                reads.clone(),
                catalog.clone(),
                self.access.clone(),
                vec![storage.clone()],
                AfsStagingSettings {
                    plan: Limits {
                        max_entries: 16_384,
                        max_steps: 256,
                    },
                    max_inventory_bytes: INVENTORY_BYTES,
                    max_concurrent: 2,
                },
            )
            .map_err(|_| "Native file staging rejected")?,
        );
        let guidance = ProcessGuidance::new(self.store.clone(), self.repositories.clone())
            .map_err(|_| "Invalid process guidance policy")?;
        let access = NativeTransferAccess::new(NativeTransferDependencies {
            control: self.store.clone(),
            pool: self.native.clone(),
            access: self.access.clone(),
            publication: self.publication.clone(),
            reads: reads.clone(),
            afs: Arc::new(owner_writer()?),
            datasets: DatasetIncoming {
                datastore: incoming.code.clone(),
                store_uuid: incoming.uuid.clone(),
                share: incoming.share.clone(),
                bindings: bindings.clone(),
                rules,
            },
            guidance: Some(guidance),
        })
        .map_err(|_| "Native transfer admission rejected")?;
        let transfers = Arc::new(
            TransferServices::new(
                self.store.clone(),
                access,
                TransferSettings {
                    limits: openmis_domain::transfer::Limits {
                        max_files: 10_000,
                        max_total_bytes: settings.max_file_bytes,
                        max_manifest_bytes: 8_388_608,
                    },
                    lifetime_seconds: settings.transfer_lifetime_seconds,
                    max_pending: 64,
                    max_concurrent: 8,
                    deadline: DEADLINE,
                    epoch: core.epoch,
                },
            )
            .map_err(|_| "Transfer fixture limits rejected")?,
        );
        let clock: Clock = Arc::new(|| chrono::Utc::now().timestamp());
        let chunks = Arc::new(
            ChunkServices::new(
                transfers,
                vec![storage.clone()],
                ChunkSettings {
                    max_concurrent: 2,
                    max_verifications: 1,
                    chunk_deadline: DEADLINE,
                    verification_deadline: Duration::from_secs(3600),
                },
                clock.clone(),
            )
            .await
            .map_err(|_| "Transfer byte service rejected")?,
        );
        Ok(Services {
            inventory: Some(inventory),
            reads: reads.clone(),
            committed: committed_files,
            bindings,
            chunks,
            dependencies: AfsWorkerDependencies {
                control: self.store.clone(),
                native: self.record_services(records, base).await?,
                catalog,
                reads,
                stager,
                storage,
            },
            worker_settings: AfsWorkerSettings {
                pathinfo,
                max_concurrent_staging: 2,
                staging_deadline: Duration::from_secs(3600),
            },
            incoming,
            clock,
        })
    }
}
