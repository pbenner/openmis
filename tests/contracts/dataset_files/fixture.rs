use super::*;
use openmis_compatibility::openbis_7_0::{
    records::ReadSettings,
    storage::{
        AuxiliaryCatalog, AuxiliaryIdentity, AuxiliaryKind, ShareBinding, StorageReader,
        StoreBinding, StoreBindings,
    },
};
use openmis_coordination::{
    publication::{
        CommittedFiles, FileReadSettings, NativeCommittedFiles, Publication, ReadLimits,
    },
    storage_participant::{StorageInventory, StorageSettings},
};
use openmis_server::services::dataset_files::DatasetFileServices;
use std::{
    fs,
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::PathBuf,
    time::Duration,
};
pub(super) struct Files {
    pub settings: StorageSettings,
    pub dss: String,
    pub afs: String,
    pub afs_root: PathBuf,
    pub expected: Vec<u8>,
    pub long_name: String,
}
impl Files {
    pub async fn prepare(db: &isolated::IsolatedStore) -> Self {
        let root = std::env::temp_dir().join(format!("openmis file HTTP ü {}", db.installation));
        fs::create_dir(&root).unwrap();
        for name in ["committed", "state", "staging"] {
            let p = root.join(name);
            fs::create_dir(&p).unwrap();
            fs::set_permissions(p, fs::Permissions::from_mode(0o700)).unwrap();
        }
        let meta = fs::metadata(&root).unwrap();
        let settings = StorageSettings {
            resource: "native-http-files".into(),
            installation: db.installation.clone(),
            epoch: 1,
            committed_root: root.join("committed"),
            state_root: root.join("state"),
            staging_root: root.join("staging"),
            max_file_bytes: 4_194_304,
            max_changes: 32,
            max_concurrency: 4,
            owner_uid: meta.uid(),
            owner_gid: meta.gid(),
            new_file_mode: 0o640,
            new_directory_mode: 0o750,
        };
        StorageInventory::open(db.store.clone(), vec![settings.clone()], None)
            .await
            .unwrap();
        let fixture: Value = serde_json::from_slice(include_bytes!(
            "../../../fixtures/openbis-7.0.0/native-files.json"
        ))
        .unwrap();
        for directory in fixture["directories"].as_array().unwrap() {
            fs::create_dir_all(settings.committed_root.join(directory.as_str().unwrap())).unwrap();
        }
        let mut dss = None;
        let mut afs = None;
        let mut expected = None;
        let mut afs_root = None;
        for f in fixture["files"].as_array().unwrap() {
            let path = PathBuf::from(f["path"].as_str().unwrap());
            let bytes = f["bytes"]
                .as_array()
                .unwrap()
                .iter()
                .map(|b| u8::try_from(b.as_u64().unwrap()).unwrap())
                .collect::<Vec<_>>();
            fs::write(settings.committed_root.join(&path), &bytes).unwrap();
            if path.ends_with("original/native.bin") {
                dss = Some(
                    path.parent()
                        .unwrap()
                        .parent()
                        .unwrap()
                        .file_name()
                        .unwrap()
                        .to_str()
                        .unwrap()
                        .to_owned(),
                );
                expected = Some(bytes.clone());
            }
            if path.ends_with("reference ü.bin")
                && !path.to_string_lossy().contains(".afs.snapshots")
            {
                afs = Some(
                    path.parent()
                        .unwrap()
                        .file_name()
                        .unwrap()
                        .to_str()
                        .unwrap()
                        .to_owned(),
                );
                afs_root = Some(settings.committed_root.join(path.parent().unwrap()));
            }
        }
        let afs_root = afs_root.unwrap();
        let long_name = format!(
            "{}/{}/{}/unicode ü.bin",
            "a".repeat(200),
            "b".repeat(200),
            "c".repeat(200)
        );
        fs::create_dir_all(afs_root.join(&long_name).parent().unwrap()).unwrap();
        fs::write(afs_root.join(&long_name), b"long native name").unwrap();
        fs::write(afs_root.join("empty.bin"), []).unwrap();
        fs::write(afs_root.join("large.bin"), vec![42_u8; 2_097_153]).unwrap();
        Self {
            settings,
            dss: dss.unwrap(),
            afs: afs.unwrap(),
            afs_root,
            expected: expected.unwrap(),
            long_name,
        }
    }
    pub async fn app(
        &self,
        fixture: &oidc_fixture::Fixture,
        db: &isolated::IsolatedStore,
    ) -> Router {
        let mut state =
            application_state_user(fixture, true, Some(db.store.clone()), "fixture_admin").await;
        let main = pool("LEGACY_REJECTION_TEST").await;
        let stores: Vec<(String, String)> =
            sqlx::query_as("SELECT code,uuid FROM data_stores ORDER BY code")
                .fetch_all(&main)
                .await
                .unwrap();
        let bindings = StoreBindings::new(
            stores
                .into_iter()
                .map(|(code, uuid)| StoreBinding {
                    code,
                    uuid,
                    shares: vec![ShareBinding {
                        id: "1".into(),
                        resource: self.settings.resource.clone(),
                        relative_prefix: "1".into(),
                    }],
                })
                .collect(),
        )
        .unwrap();
        let publication = Publication::new(
            db.store.clone(),
            ReadLimits {
                max_resources: 32,
                max_response_bytes: 1_048_576,
                max_active_reads: 4,
                max_wait: Duration::ZERO,
                poll_interval: Duration::from_millis(10),
                deadline: Duration::from_secs(5),
            },
        )
        .unwrap();
        let files = CommittedFiles::open(
            db.store.clone(),
            FileReadSettings {
                resource: self.settings.resource.clone(),
                root: self.settings.committed_root.clone(),
                max_file_bytes: 4_194_304,
                max_open_files: 4,
                max_lifetime: Duration::from_secs(30),
                chunk_deadline: Duration::from_secs(2),
            },
        )
        .await
        .unwrap();
        let mut url =
            url::Url::parse(&std::env::var("OPENMIS_LEGACY_REJECTION_TEST_URL").unwrap()).unwrap();
        url.set_path("pathinfo_prod");
        let options: PgConnectOptions = url.as_str().parse().unwrap();
        let pathinfo = PgPoolOptions::new()
            .max_connections(1)
            .connect_with(options.disable_statement_logging())
            .await
            .unwrap();
        let observed: Value = serde_json::from_slice(include_bytes!(
            "../../../fixtures/openbis-7.0.0/assessment-observation.json"
        ))
        .unwrap();
        let pathinfo = AuxiliaryCatalog::new(
            pathinfo,
            AuxiliaryIdentity {
                kind: AuxiliaryKind::PathInfo,
                database: "pathinfo_prod".into(),
                system_identifier: observed["databases"]["pathinfo"]["configured_cluster"]
                    .as_str()
                    .unwrap()
                    .into(),
            },
        )
        .await
        .unwrap();
        let reader = StorageReader::new(
            main.clone(),
            AccessDirectory::new(main, true),
            publication.clone(),
            NativeCommittedFiles::new(publication, vec![files]).unwrap(),
            bindings,
            Some(pathinfo),
            ReadSettings {
                max_page_size: 200,
                max_scan: 4096,
                max_native_bytes: 1_048_576,
                deadline: Duration::from_secs(5),
            },
        )
        .unwrap();
        ServiceState::attach_dataset_files(
            &mut state,
            DatasetFileServices::new(reader, db.store.clone(), 1).unwrap(),
        )
        .unwrap();
        app(state)
    }
}
