use super::{isolated, storage_settings};
use openmis_compatibility::openbis_7_0::{
    access::AccessDirectory,
    records::{ReadBarrier, ReadError, ReadSettings},
    storage::{
        AuxiliaryCatalog, AuxiliaryIdentity, AuxiliaryKind, FileBrowse, NativeDownload,
        ShareBinding, StorageAvailability, StorageError, StorageReader, StoreBinding,
        StoreBindings,
    },
};
use openmis_coordination::{
    publication::{
        CommittedFiles, FileReadSettings, NativeCommittedFiles, Publication, ReadLimits,
        RecordPermit,
    },
    storage_participant::StorageInventory,
};
use sqlx::{
    ConnectOptions, PgPool,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::{
    fs,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

#[derive(Clone)]
struct Boundary {
    publication: Publication,
    reject: Arc<AtomicBool>,
}
impl ReadBarrier for Boundary {
    type Permit = RecordPermit;
    async fn enter(&self, r: Vec<String>) -> Result<RecordPermit, ReadError> {
        self.publication.enter(r).await
    }
    fn revision<'a>(&self, p: &'a RecordPermit) -> &'a str {
        self.publication.revision(p)
    }
    fn cursor_revision<'a>(&self, p: &'a RecordPermit) -> &'a str {
        self.publication.cursor_revision(p)
    }
    fn record_revision(&self, p: &RecordPermit, r: &[String]) -> Result<String, ReadError> {
        self.publication.record_revision(p, r)
    }
    async fn finish(&self, p: RecordPermit) -> Result<(), ReadError> {
        self.publication.finish(p).await?;
        if self.reject.load(Ordering::SeqCst) {
            Err(ReadError::Unavailable)
        } else {
            Ok(())
        }
    }
}
async fn pool(suffix: &str) -> PgPool {
    PgPoolOptions::new()
        .max_connections(2)
        .connect_with(
            std::env::var(format!("OPENMIS_NATIVE_{suffix}_URL"))
                .expect("Isolated native fixture required")
                .parse::<PgConnectOptions>()
                .unwrap()
                .disable_statement_logging(),
        )
        .await
        .unwrap()
}
#[tokio::test]
async fn native_dss_and_afs_bytes_are_authorized_bounded_and_pinned() {
    let oracle: serde_json::Value = serde_json::from_slice(
        &fs::read(
            std::env::var("OPENMIS_NATIVE_OBSERVATIONS").expect("Native API oracle required"),
        )
        .unwrap(),
    )
    .unwrap();
    let bytes: serde_json::Value = serde_json::from_slice(
        &fs::read(
            std::env::var("OPENMIS_NATIVE_VALIDATION_OBSERVATIONS")
                .expect("Native committed bytes fixture required"),
        )
        .unwrap(),
    )
    .unwrap();
    let g = isolated::create().await;
    let settings = storage_settings(&g.installation);
    StorageInventory::open(g.store.clone(), vec![settings.clone()], None)
        .await
        .unwrap();
    for directory in bytes["directories"].as_array().unwrap() {
        fs::create_dir_all(settings.committed_root.join(directory.as_str().unwrap())).unwrap();
    }
    for file in bytes["files"].as_array().unwrap() {
        let path = settings.committed_root.join(file["path"].as_str().unwrap());
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let data = file["bytes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|b| u8::try_from(b.as_u64().unwrap()).unwrap())
            .collect::<Vec<_>>();
        fs::write(path, data).unwrap();
    }
    let main = pool("MAIN").await;
    let access = AccessDirectory::new(main.clone(), true);
    let actor = access
        .by_name("fixture_admin")
        .await
        .unwrap()
        .unwrap()
        .identity
        .id;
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
                    resource: "storage-main".into(),
                    relative_prefix: "1".into(),
                }],
            })
            .collect(),
    )
    .unwrap();
    let publication = Publication::new(
        g.store.clone(),
        ReadLimits {
            max_resources: 32,
            max_response_bytes: 1_048_576,
            max_active_reads: 4,
            max_wait: Duration::from_millis(100),
            poll_interval: Duration::from_millis(10),
            deadline: Duration::from_secs(5),
        },
    )
    .unwrap();
    let boundary = Boundary {
        publication: publication.clone(),
        reject: Arc::default(),
    };
    let files = CommittedFiles::open(
        g.store.clone(),
        FileReadSettings {
            resource: "storage-main".into(),
            root: settings.committed_root.clone(),
            max_file_bytes: 4096,
            max_open_files: 4,
            max_lifetime: Duration::from_secs(30),
            chunk_deadline: Duration::from_secs(2),
        },
    )
    .await
    .unwrap();
    let pathinfo = AuxiliaryCatalog::new(
        pool("PATHINFO").await,
        AuxiliaryIdentity {
            kind: AuxiliaryKind::PathInfo,
            database: std::env::var("OPENMIS_NATIVE_PATHINFO_DATABASE").unwrap(),
            system_identifier: std::env::var("OPENMIS_NATIVE_PATHINFO_SYSTEM_IDENTIFIER").unwrap(),
        },
    )
    .await
    .unwrap();
    let reader = StorageReader::new(
        main.clone(),
        access,
        boundary.clone(),
        NativeCommittedFiles::new(publication, vec![files]).unwrap(),
        bindings,
        Some(pathinfo),
        ReadSettings {
            max_page_size: 256,
            max_scan: 4096,
            max_native_bytes: 1_048_576,
            deadline: Duration::from_secs(5),
        },
    )
    .unwrap();
    let dss = oracle["cases"]["dss_files"]["dataset"]["permId"]
        .as_str()
        .unwrap();
    let afs = oracle["cases"]["afs_files"]["owner"].as_str().unwrap();
    for (id, path) in [(dss, "original/native.bin"), (afs, "reference ü.bin")] {
        let page = reader
            .list(&actor, 0, id, FileBrowse::first(256))
            .await
            .unwrap();
        assert_eq!(page.availability, StorageAvailability::Available);
        let file = page.items.iter().find(|f| f.path == path).unwrap();
        assert_eq!(file.size, Some(25));
        assert!(!file.directory);
        let mut download = reader.download(&actor, 0, id, path).await.unwrap();
        assert_eq!(
            download.sha256(),
            oracle["cases"]["afs_files"]["sha256"].as_str()
        );
        let expected = download.read_chunk(0, 128).await.unwrap();
        assert_eq!(expected.len(), 25);
        let mut page = reader
            .list(&actor, 0, id, FileBrowse::first(2))
            .await
            .unwrap();
        let mut all = page.items;
        while let Some(next) = page.next {
            page = reader
                .list(
                    &actor,
                    0,
                    id,
                    FileBrowse {
                        limit: 2,
                        after: Some(next),
                    },
                )
                .await
                .unwrap();
            all.extend(page.items);
        }
        assert_eq!(
            all,
            reader
                .list(&actor, 0, id, FileBrowse::first(256))
                .await
                .unwrap()
                .items
        );
    }
    let dss_page = reader
        .list(&actor, 0, dss, FileBrowse::first(256))
        .await
        .unwrap();
    let native = oracle["cases"]["dss_files"]["files"].as_array().unwrap();
    assert_eq!(dss_page.items.len(), native.len());
    for f in &dss_page.items {
        let n = native.iter().find(|n| n["path"] == f.path).unwrap();
        assert_eq!(f.directory, n["directory"].as_bool().unwrap());
        assert_eq!(f.size, Some(n["fileLength"].as_u64().unwrap()));
    }
    let afs_page = reader
        .list(&actor, 0, afs, FileBrowse::first(256))
        .await
        .unwrap();
    let listing = oracle["cases"]["afs_files"]["listing"].as_str().unwrap();
    for line in listing.lines() {
        let fields: Vec<_> = line.split('\t').collect();
        assert!(
            afs_page
                .items
                .iter()
                .any(|f| f.path == fields[1].trim_start_matches('/')
                    && f.directory == (fields[3] == "true"))
        );
    }
    assert_eq!(afs_page.items.len(), listing.lines().count() + 1);
    assert!(matches!(
        reader.download(&actor, 0, afs, ".afs/private").await,
        Err(StorageError::NotFound)
    ));
    assert!(matches!(
        reader.download(&actor, 0, afs, "nested/.afs/private").await,
        Err(StorageError::NotFound)
    ));
    let external = oracle["cases"]["unavailable_files"]["unavailable_external_reference"]["permId"]
        .as_str()
        .unwrap();
    let linked = reader
        .list(&actor, 0, external, FileBrowse::first(256))
        .await
        .unwrap();
    assert_eq!(linked.availability, StorageAvailability::External);
    assert!(linked.items.is_empty());
    assert!(!linked.external_references.is_empty());
    assert!(matches!(
        reader.download(&actor, 0, external, "anything").await,
        Err(StorageError::Unavailable)
    ));
    assert!(matches!(
        reader.download(&actor, 0, dss, "../secret").await,
        Err(StorageError::InvalidPath)
    ));
    let observer = AccessDirectory::new(main.clone(), true)
        .by_name("fixture_observer")
        .await
        .unwrap()
        .unwrap()
        .identity
        .id;
    // Internal types restrict edits, not authorized file reads.
    assert!(
        reader
            .list(&observer, 0, afs, FileBrowse::first(256))
            .await
            .is_ok()
    );
    let unprivileged = AccessDirectory::new(main.clone(), true)
        .by_name("system")
        .await
        .unwrap()
        .unwrap()
        .identity
        .id;
    assert_eq!(
        reader
            .list(&unprivileged, 0, afs, FileBrowse::first(256))
            .await
            .unwrap_err(),
        StorageError::NotFound
    );
    assert_eq!(
        reader
            .list("unknown", 0, dss, FileBrowse::first(256))
            .await
            .unwrap_err(),
        StorageError::NotFound
    );
    assert_eq!(
        reader
            .list(&actor, 0, "missing", FileBrowse::first(256))
            .await
            .unwrap_err(),
        StorageError::NotFound
    );
    let cursor = reader
        .list(&actor, 0, afs, FileBrowse::first(2))
        .await
        .unwrap()
        .next
        .unwrap();
    assert_eq!(
        reader
            .list(
                &observer,
                0,
                afs,
                FileBrowse {
                    limit: 2,
                    after: Some(cursor.clone())
                }
            )
            .await
            .unwrap_err(),
        StorageError::InvalidConfiguration
    );
    assert_eq!(
        reader
            .list(
                &actor,
                0,
                dss,
                FileBrowse {
                    limit: 2,
                    after: Some(cursor.clone())
                }
            )
            .await
            .unwrap_err(),
        StorageError::InvalidConfiguration
    );
    let (afs_location,dss_location):(String,String)=sqlx::query_as("SELECT (SELECT location FROM external_data e JOIN data_all d ON d.id=e.id WHERE d.code=$1),(SELECT location FROM external_data e JOIN data_all d ON d.id=e.id WHERE d.code=$2)").bind(afs).bind(dss).fetch_one(&main).await.unwrap();
    fs::write(
        settings
            .committed_root
            .join("1")
            .join(&afs_location)
            .join("added ü.bin"),
        b"new file",
    )
    .unwrap();
    assert_eq!(
        reader
            .list(
                &actor,
                0,
                afs,
                FileBrowse {
                    limit: 2,
                    after: Some(cursor)
                }
            )
            .await
            .unwrap_err(),
        StorageError::StaleCursor
    );
    // These are temporary metadata states in an isolated native database copy;
    // no Java service uses this copy and this does not execute an archive job.
    for (status, expected) in [
        ("ARCHIVED", StorageAvailability::Archived),
        ("ARCHIVE_PENDING", StorageAvailability::Unavailable),
        ("UNARCHIVE_PENDING", StorageAvailability::Unavailable),
        ("BACKUP_PENDING", StorageAvailability::Unavailable),
    ] {
        sqlx::query(
            "UPDATE external_data SET status=$1 WHERE id=(SELECT id FROM data_all WHERE code=$2)",
        )
        .bind(status)
        .bind(dss)
        .execute(&main)
        .await
        .unwrap();
        let listing = reader.list(&actor, 0, dss, FileBrowse::first(256)).await;
        let download = reader.download(&actor, 0, dss, "original/native.bin").await;
        sqlx::query("UPDATE external_data SET status='AVAILABLE' WHERE id=(SELECT id FROM data_all WHERE code=$1)").bind(dss).execute(&main).await.unwrap();
        let listing = listing.unwrap();
        assert_eq!(listing.availability, expected);
        assert!(listing.index_available);
        assert_eq!(listing.items.len(), 3);
        assert!(matches!(download, Err(StorageError::Unavailable)));
        let openmis_domain::entities::dataset::Storage::Physical(storage) = listing.native_storage
        else {
            panic!("Physical reference expected")
        };
        assert_eq!(storage.location, dss_location);
    }
    let mut download = reader
        .download(&actor, 0, dss, "original/native.bin")
        .await
        .unwrap();
    let replacement = settings.committed_root.join("replacement.bin");
    fs::write(&replacement, b"different committed bytes").unwrap();
    fs::rename(
        replacement,
        settings
            .committed_root
            .join("1")
            .join(&dss_location)
            .join("original/native.bin"),
    )
    .unwrap();
    assert_eq!(
        download.sha256(),
        oracle["cases"]["afs_files"]["sha256"].as_str()
    );
    assert_eq!(download.read_chunk(0, 128).await.unwrap().len(), 25);
    boundary.reject.store(true, Ordering::SeqCst);
    assert_eq!(
        reader
            .list(&actor, 0, dss, FileBrowse::first(256))
            .await
            .unwrap_err(),
        StorageError::Unavailable
    );
    assert!(matches!(
        reader.download(&actor, 0, dss, "original/native.bin").await,
        Err(StorageError::Unavailable)
    ));
}
