use super::*;
use openmis_compatibility::openbis_7_0::afs::AfsOwnerReader;
use openmis_coordination::{
    publication::{CommittedFiles, FileReadSettings, NativeCommittedFiles},
    storage_participant::StorageSettings,
};
use openmis_server::services::files::{AfsReadServices, AfsReadSettings};
use std::time::Duration;
pub async fn identities(
    f: &model_fixture::Fixture,
    reader: &AfsReadServices,
    settings: &StorageSettings,
    owner: &Owner,
) {
    use openmis_compatibility::openbis_7_0::{records::ReadBarrier, storage::StorageError};
    use openmis_coordination::{
        file_extensions::OwnerRef, file_identities::FileObservation,
        storage_participant::StorageParticipant,
    };
    let view = reader
        .observe(&f.actor, chrono::Utc::now().timestamp(), owner)
        .await
        .unwrap();
    let owner_ref = OwnerRef {
        kind: "objects".into(),
        id: owner.id.clone(),
    };
    let mut scopes = view.owner.publication_scopes.clone();
    scopes.push(owner_ref.scope());
    let permit = f.publication.enter(scopes).await.unwrap();
    let storage = StorageParticipant::open(f.store.clone(), settings.clone(), None)
        .await
        .unwrap();
    let tree = view.tree.as_ref().unwrap();
    let mut observations = Vec::new();
    for path in ["/", "/folder", "/folder/file"] {
        let physical = if path == "/" {
            tree.root().to_owned()
        } else {
            format!("{}{path}", tree.root())
        };
        observations.push(FileObservation {
            owner: owner_ref.clone(),
            resource: settings.resource.clone(),
            logical_path: path.into(),
            object: storage
                .object_identity(&physical, &tree.entries()[&physical])
                .await
                .unwrap(),
        });
    }
    let entries = f
        .publication
        .observe_file_identities(&permit, observations)
        .await
        .unwrap();
    f.publication.finish(permit).await.unwrap();
    for entry in &entries {
        let resolved = reader
            .resolve(&f.actor, chrono::Utc::now().timestamp(), &entry.id)
            .await
            .unwrap();
        assert_eq!(resolved.entry.binding, *entry);
        assert_eq!(
            resolved.entry.version.is_directory(),
            entry.logical_path != "/folder/file"
        );
        assert!(resolved.entry.annotation.is_none());
        assert!(matches!(
            reader
                .resolve("unknown", chrono::Utc::now().timestamp(), &entry.id)
                .await,
            Err(StorageError::NotFound)
        ));
    }
    let file = &entries[2];
    let now = chrono::Utc::now().timestamp();
    let initial = reader.resolve(&f.actor, now, &file.id).await.unwrap();
    let path = settings
        .committed_root
        .join(format!("{}{}", tree.root(), file.logical_path));
    let original = fs::read(&path).unwrap();
    fs::write(&path, b"in-place edit").unwrap();
    let changed = reader.resolve(&f.actor, now, &file.id).await.unwrap();
    assert_eq!(changed.entry.binding.id, file.id);
    assert_ne!(changed.entry.revision, initial.entry.revision);
    fs::write(&path, &original).unwrap();
    let held = settings.state_root.join("retained-test-original");
    fs::rename(&path, &held).unwrap();
    fs::write(&path, &original).unwrap();
    assert!(matches!(
        reader.resolve(&f.actor, now, &file.id).await,
        Err(StorageError::NotFound)
    ));
    fs::remove_file(&path).unwrap();
    fs::rename(held, &path).unwrap();
    assert_eq!(
        reader
            .resolve(&f.actor, now, &file.id)
            .await
            .unwrap()
            .entry
            .binding
            .id,
        file.id
    );
}
pub async fn missing_root(
    f: &model_fixture::Fixture,
    reader: &Arc<AfsReadServices>,
    settings: &StorageSettings,
    owner: &Owner,
    location: &CommittedLocation,
) {
    let root = settings.committed_root.join(&location.relative_directory);
    let moved = root.with_file_name(format!("{}-temporarily-unavailable", owner.id));
    fs::rename(&root, &moved).unwrap();
    let snapshots = openmis_server::services::snapshots::SnapshotServices::new(
        f.store.clone(),
        reader.clone(),
        2,
        Duration::from_secs(10),
    )
    .unwrap();
    assert!(matches!(
        snapshots
            .get(
                &f.actor,
                chrono::Utc::now().timestamp(),
                "captured-group-false"
            )
            .await,
        Err(openmis_compatibility::openbis_7_0::storage::StorageError::NotFound)
    ));
    let retained = snapshots
        .get(
            &f.actor,
            chrono::Utc::now().timestamp(),
            "captured-group-false-1",
        )
        .await
        .unwrap();
    assert_eq!(retained.value.id.0, "captured-group-false-1");
    let entries = snapshots
        .entries(
            &f.actor,
            chrono::Utc::now().timestamp(),
            "captured-group-false-1",
            openmis_server::services::records::PageRequest {
                limit: 1,
                cursor: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(entries.value.items.len(), 1);
    let captured = &entries.value.items[0];
    assert!(matches!(
        reader
            .download_version(
                &f.actor,
                chrono::Utc::now().timestamp(),
                &captured.file_id.0,
                Some(&captured.file_version.0)
            )
            .await,
        Err(openmis_compatibility::openbis_7_0::storage::StorageError::Unavailable)
    ));
    assert!(matches!(
        reader
            .observe(&f.actor, chrono::Utc::now().timestamp(), owner)
            .await,
        Err(openmis_compatibility::openbis_7_0::storage::StorageError::Unavailable)
    ));
    fs::rename(&moved, &root).unwrap();
    reader
        .observe(&f.actor, chrono::Utc::now().timestamp(), owner)
        .await
        .unwrap();
}

pub async fn snapshot_integrity(
    f: &model_fixture::Fixture,
    reader: &AfsReadServices,
    settings: &StorageSettings,
    owner: &Owner,
) {
    let group = f
        .store
        .file_snapshot("captured-group-false")
        .await
        .unwrap()
        .unwrap();
    let entry = &group.manifest.entries[0];
    let now = chrono::Utc::now().timestamp();
    let view = reader.observe(&f.actor, now, owner).await.unwrap();
    let location = view.owner.location.as_ref().unwrap();
    let tree = view.tree.as_ref().unwrap();
    let selected = openmis_coordination::afs::snapshots::resolve(
        &entry.storage_reference,
        &entry.version,
        &location.resource,
        &location.relative_directory,
        tree,
    )
    .unwrap()
    .unwrap();
    let path = settings.committed_root.join(&selected.path);
    let original = fs::read(&path).unwrap();
    let modified = fs::metadata(&path).unwrap().modified().unwrap();
    let mut corrupted = original.clone();
    corrupted[0] ^= 1;
    fs::write(&path, corrupted).unwrap();
    fs::File::open(&path)
        .unwrap()
        .set_times(fs::FileTimes::new().set_modified(modified))
        .unwrap();
    // Same identity, length and restored mtime do not prove captured bytes.
    assert!(matches!(
        reader
            .download_version(&f.actor, now, &entry.file_id, Some(&entry.version))
            .await,
        Err(openmis_compatibility::openbis_7_0::storage::StorageError::IdentityMismatch)
    ));
    fs::write(&path, &original).unwrap();
    fs::File::open(&path)
        .unwrap()
        .set_times(fs::FileTimes::new().set_modified(modified))
        .unwrap();
    let mut download = reader
        .download_version(&f.actor, now, &entry.file_id, Some(&entry.version))
        .await
        .unwrap();
    assert_eq!(
        download.pinned.read_chunk(0, 65536).await.unwrap(),
        original
    );
}

pub async fn services(
    f: &model_fixture::Fixture,
    bindings: StoreBindings,
    settings: &StorageSettings,
) -> AfsReadServices {
    let files = CommittedFiles::open(
        f.store.clone(),
        FileReadSettings {
            resource: settings.resource.clone(),
            root: settings.committed_root.clone(),
            max_file_bytes: settings.max_file_bytes,
            max_open_files: 4,
            max_lifetime: Duration::from_secs(60),
            chunk_deadline: Duration::from_secs(2),
        },
    )
    .await
    .unwrap();
    AfsReadServices::new(
        f.store.clone(),
        AfsOwnerReader::new(
            f.native.clone(),
            f.access.clone(),
            bindings,
            65536,
            Duration::from_secs(5),
        )
        .unwrap(),
        f.publication.clone(),
        NativeCommittedFiles::new(f.publication.clone(), vec![files]).unwrap(),
        AfsReadSettings {
            max_entries: 64,
            max_bytes: 65536,
            deadline: Duration::from_secs(10),
        },
    )
    .unwrap()
}
