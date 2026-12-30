use super::*;

#[tokio::test]
async fn object_identity_survives_rename_and_edits_but_not_recreation_or_copy() {
    let db = isolated::create().await;
    let settings = settings(&db.installation);
    let root = &settings.committed_root;
    fs::write(root.join("source"), b"first").unwrap();
    let storage = StorageParticipant::open(db.store.clone(), settings.clone(), None)
        .await
        .unwrap();
    let original = storage.inspect("source").await.unwrap().unwrap();
    let identity = storage.object_identity("source", &original).await.unwrap();
    fs::rename(root.join("source"), root.join("renamed ü")).unwrap();
    assert_eq!(
        storage
            .object_identity("renamed ü", &original)
            .await
            .unwrap(),
        identity
    );
    fs::write(root.join("renamed ü"), b"changed in place").unwrap();
    assert_eq!(
        storage
            .object_identity("renamed ü", &original)
            .await
            .unwrap_err(),
        StorageError::Conflict
    );
    let current = storage.inspect("renamed ü").await.unwrap().unwrap();
    assert_eq!(
        storage
            .object_identity("renamed ü", &current)
            .await
            .unwrap(),
        identity
    );
    let image = storage.stage_copy("renamed ü", &current).await.unwrap();
    let copied = storage.staged_identity(&image).await.unwrap();
    assert_ne!(copied, identity);
    // Keep the original open to force a distinct inode for the recreated path.
    let held = fs::File::open(root.join("renamed ü")).unwrap();
    fs::remove_file(root.join("renamed ü")).unwrap();
    fs::write(root.join("renamed ü"), b"changed in place").unwrap();
    let recreated = storage.inspect("renamed ü").await.unwrap().unwrap();
    assert_ne!(
        storage
            .object_identity("renamed ü", &recreated)
            .await
            .unwrap(),
        identity
    );
    drop(held);
    std::os::unix::fs::symlink(root.join("renamed ü"), root.join("link")).unwrap();
    assert_eq!(
        storage
            .object_identity("link", &recreated)
            .await
            .unwrap_err(),
        StorageError::UnsafePath
    );
    let operation = admit(
        &db.store,
        &storage,
        vec![StorageChange::Put {
            path: "published".into(),
            expected: None,
            content: image,
        }],
    )
    .await;
    let store = &db.store;
    let ticket = store
        .participants(&operation, 1)
        .await
        .unwrap()
        .pop()
        .unwrap();
    storage.prepare(&ticket).await.unwrap();
    let permit = store
        .record_decision(&operation, 1, decision(Outcome::Commit))
        .await
        .unwrap();
    storage.resolve(&permit, &ticket).await.unwrap();
    let final_version = storage.inspect("published").await.unwrap().unwrap();
    assert_eq!(
        storage
            .object_identity("published", &final_version)
            .await
            .unwrap(),
        copied
    );
    storage
        .verify_publication(&operation, 1, Outcome::Commit)
        .await
        .unwrap();
    let path = root.join("published");
    let modified = fs::metadata(&path).unwrap().modified().unwrap();
    fs::write(&path, b"corrupt in place").unwrap();
    assert_eq!(
        storage
            .verify_publication(&operation, 1, Outcome::Commit)
            .await
            .unwrap_err(),
        StorageError::IntegrityIncident
    );
    fs::write(&path, b"changed in place").unwrap();
    fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(modified)
        .unwrap();
    storage
        .verify_publication(&operation, 1, Outcome::Commit)
        .await
        .unwrap();
}
