use super::*;
use openmis_coordination::{
    coordinator::{CoordinatorLimits, CoordinatorObserver},
    operation::OperationLimits,
    participant::{PgInventory, PgParticipantSettings},
    publication::ReadLimits,
    storage_participant::{StorageInventory, StorageSettings},
};
use std::{
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::PathBuf,
    time::Duration,
};
pub struct Fixture {
    pub db: isolated::IsolatedStore,
    pub settings: StorageSettings,
    pub storage: StorageParticipant,
    pub publication: Publication,
}
pub async fn fixture() -> Fixture {
    let db = isolated::create().await;
    let base = PathBuf::from(
        std::env::var_os("OPENMIS_STORAGE_TEST_ROOT").expect("Explicit fixture root required"),
    );
    assert!(base.is_absolute());
    let root = base.join(&db.installation);
    for name in ["native", "state", "staging"] {
        let path = root.join(name);
        fs::create_dir_all(&path).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let stat = fs::metadata(&root).unwrap();
    let settings = StorageSettings {
        resource: "storage-main".into(),
        installation: db.installation.clone(),
        epoch: 1,
        committed_root: root.join("native"),
        state_root: root.join("state"),
        staging_root: root.join("staging"),
        max_file_bytes: 1048576,
        max_changes: 32,
        max_concurrency: 4,
        owner_uid: stat.uid(),
        owner_gid: stat.gid(),
        new_file_mode: 0o640,
        new_directory_mode: 0o750,
    };
    let storage = StorageParticipant::open(db.store.clone(), settings.clone(), None)
        .await
        .unwrap();
    let publication = Publication::new(
        db.store.clone(),
        ReadLimits {
            max_resources: 32,
            max_response_bytes: 1048576,
            max_active_reads: 8,
            max_wait: Duration::ZERO,
            poll_interval: Duration::from_millis(10),
            deadline: Duration::from_secs(10),
        },
    )
    .unwrap();
    Fixture {
        db,
        settings,
        storage,
        publication,
    }
}
impl Fixture {
    pub async fn coordinator(&self, observer: Option<Arc<dyn CoordinatorObserver>>) -> Coordinator {
        Coordinator::open(
            self.db.store.clone(),
            1,
            PgInventory::connect(vec![PgParticipantSettings {
                resource: "identity-fixture".into(),
                database_url: std::env::var("OPENMIS_PARTICIPANT_A_URL")
                    .expect("Explicit fixture participant required"),
                database: std::env::var("OPENMIS_PARTICIPANT_A_DATABASE").unwrap(),
                role: std::env::var("OPENMIS_PARTICIPANT_A_ROLE").unwrap(),
                system_identifier: std::env::var("OPENMIS_PARTICIPANT_A_SYSTEM_IDENTIFIER")
                    .unwrap(),
                prepare_budget: 32,
                max_connections: 2,
                statement_timeout_seconds: 5,
            }])
            .await
            .unwrap(),
            StorageInventory::open(self.db.store.clone(), vec![self.settings.clone()], None)
                .await
                .unwrap(),
            CoordinatorLimits {
                operations: OperationLimits {
                    max_pending: 64,
                    max_request_bytes: 65536,
                    max_targets: 64,
                },
                max_active: 2,
                max_result_bytes: 65536,
            },
            observer,
        )
        .await
        .unwrap()
    }
    pub async fn observation(&self, path: &str, owner: OwnerRef) -> FileObservation {
        let version = self.storage.inspect(path).await.unwrap().unwrap();
        FileObservation {
            owner,
            resource: self.settings.resource.clone(),
            logical_path: format!("/{path}"),
            object: self.storage.object_identity(path, &version).await.unwrap(),
        }
    }
    pub async fn register(&self, path: &str, owner: OwnerRef) -> FileBinding {
        let observation = self.observation(path, owner).await;
        let permit = self
            .publication
            .enter(vec![
                observation.owner.scope(),
                openmis_compatibility::openbis_7_0::storage::storage_resource(
                    &observation.resource,
                ),
            ])
            .await
            .unwrap();
        let binding = self
            .publication
            .observe_file_identities(&permit, vec![observation])
            .await
            .unwrap()
            .pop()
            .unwrap();
        self.publication.finish(permit).await.unwrap();
        binding
    }
}
