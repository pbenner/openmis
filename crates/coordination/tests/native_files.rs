#[path = "support/isolated.rs"]
#[allow(
    dead_code,
    reason = "Shared control fixture exposes administrator handles for mutation suites."
)]
mod isolated;
#[path = "support/native_storage.rs"]
mod native_storage;
use openmis_compatibility::openbis_7_0::{
    records::ReadBarrier,
    storage::{CommittedLocation, NativeDownload, NativeFiles, StorageError, storage_resource},
};
use openmis_coordination::{
    publication::{
        CommittedFiles, FileReadSettings, NativeCommittedFiles, Publication, ReadLimits,
    },
    storage_participant::StorageInventory,
};
use std::{fs, time::Duration};

#[tokio::test]
async fn native_file_capabilities_enumerate_safely_and_pin_one_committed_inode() {
    let g = isolated::create().await;
    let settings = storage_settings(&g.installation);
    StorageInventory::open(g.store.clone(), vec![settings.clone()], None)
        .await
        .unwrap();
    fs::create_dir(settings.committed_root.join("dataset ü")).unwrap();
    fs::create_dir(settings.committed_root.join("dataset ü/original")).unwrap();
    fs::write(
        settings
            .committed_root
            .join("dataset ü/original/native.bin"),
        b"original bytes",
    )
    .unwrap();
    let limits = ReadLimits {
        max_resources: 16,
        max_response_bytes: 8192,
        max_active_reads: 4,
        max_wait: Duration::from_millis(100),
        poll_interval: Duration::from_millis(10),
        deadline: Duration::from_secs(5),
    };
    let publication = Publication::new(g.store.clone(), limits).unwrap();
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
    let registry = NativeCommittedFiles::new(publication.clone(), vec![files]).unwrap();
    let location = CommittedLocation {
        resource: "storage-main".into(),
        relative_directory: "dataset ü".into(),
    };
    let permit = publication
        .enter(vec![storage_resource("storage-main")])
        .await
        .unwrap();
    let listed = registry
        .inventory(&permit, &location, 64, 8192)
        .await
        .unwrap();
    assert_eq!(listed.len(), 3);
    let tree = registry.tree(&permit, &location, 64, 8192).await.unwrap();
    assert_eq!(tree.entries().len(), 3);
    assert!(tree.entries()[tree.root()].is_directory());
    assert!(matches!(
        registry.tree(&permit, &location, 1, 8192).await,
        Err(StorageError::Capacity)
    ));
    assert!(
        listed
            .iter()
            .any(|e| e.path == "original/native.bin" && !e.directory && e.size == 14)
    );
    assert!(matches!(
        registry.inventory(&permit, &location, 1, 8192).await,
        Err(StorageError::Capacity)
    ));
    assert!(matches!(
        registry.pin(&permit, &location, "../outside").await,
        Err(StorageError::InvalidPath)
    ));
    let mut pinned = registry
        .pin(&permit, &location, "original/native.bin")
        .await
        .unwrap();
    assert_eq!(NativeDownload::len(&pinned), 14);
    assert_eq!(pinned.sha256().unwrap().len(), 64);
    publication.finish(permit).await.unwrap();
    fs::write(
        settings.committed_root.join("replacement"),
        b"replacement bytes",
    )
    .unwrap();
    fs::rename(
        settings.committed_root.join("replacement"),
        settings
            .committed_root
            .join("dataset ü/original/native.bin"),
    )
    .unwrap();
    assert_eq!(
        NativeDownload::read_chunk(&mut pinned, 0, 64)
            .await
            .unwrap(),
        b"original bytes"
    );
    let wrong = publication
        .enter(vec!["record:unrelated".into()])
        .await
        .unwrap();
    assert!(matches!(
        registry.inventory(&wrong, &location, 64, 8192).await,
        Err(StorageError::Unavailable)
    ));
    assert!(matches!(
        registry.tree(&wrong, &location, 64, 8192).await,
        Err(StorageError::Unavailable)
    ));
    publication.finish(wrong).await.unwrap();
    let other = Publication::new(g.store.clone(), limits).unwrap();
    let foreign = other
        .enter(vec![storage_resource("storage-main")])
        .await
        .unwrap();
    assert!(matches!(
        registry.inventory(&foreign, &location, 64, 8192).await,
        Err(StorageError::Unavailable)
    ));
    assert!(matches!(
        registry.tree(&foreign, &location, 64, 8192).await,
        Err(StorageError::Unavailable)
    ));
    other.finish(foreign).await.unwrap();
    std::os::unix::fs::symlink(
        settings.state_root.join("private"),
        settings.committed_root.join("dataset ü/escape"),
    )
    .unwrap();
    let permit = publication
        .enter(vec![storage_resource("storage-main")])
        .await
        .unwrap();
    assert!(
        registry
            .inventory(&permit, &location, 64, 8192)
            .await
            .is_err()
    );
    assert!(registry.pin(&permit, &location, "escape").await.is_err());
    assert!(registry.tree(&permit, &location, 64, 8192).await.is_err());
    publication.finish(permit).await.unwrap();
}

fn storage_settings(
    installation: &str,
) -> openmis_coordination::storage_participant::StorageSettings {
    use std::{
        os::unix::fs::{MetadataExt, PermissionsExt},
        path::PathBuf,
        time::{SystemTime, UNIX_EPOCH},
    };
    let root = PathBuf::from(
        std::env::var("OPENMIS_STORAGE_TEST_ROOT")
            .expect("Explicit private storage fixture root required"),
    )
    .join(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
            .to_string(),
    );
    assert!(root.is_absolute());
    fs::create_dir(&root).unwrap();
    for name in ["native", "state", "staging"] {
        let p = root.join(name);
        fs::create_dir(&p).unwrap();
        fs::set_permissions(p, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let metadata = fs::metadata(&root).unwrap();
    openmis_coordination::storage_participant::StorageSettings {
        resource: "storage-main".into(),
        installation: installation.into(),
        epoch: 1,
        committed_root: root.join("native"),
        state_root: root.join("state"),
        staging_root: root.join("staging"),
        max_file_bytes: 4096,
        max_changes: 32,
        max_concurrency: 4,
        owner_uid: metadata.uid(),
        owner_gid: metadata.gid(),
        new_file_mode: 0o640,
        new_directory_mode: 0o750,
    }
}
