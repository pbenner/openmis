use openmis_desktop::transfers::{CHUNK_BYTES, Selections};
use std::{
    fs,
    io::{Read, Seek, SeekFrom, Write},
};

#[test]
fn native_directory_selection_keeps_relative_paths_and_rejects_symlink_traversal() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("folder ü");
    fs::create_dir_all(root.join("nested")).unwrap();
    fs::write(root.join("empty"), []).unwrap();
    fs::write(root.join("nested/data"), b"data").unwrap();
    let mut selected = Selections::new(10);
    let files = selected
        .approve_files(std::slice::from_ref(&root), true)
        .unwrap();
    assert_eq!(
        files.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(),
        vec!["folder ü/empty", "folder ü/nested/data"]
    );
    assert_eq!(
        selected.read_range(&files[1].handle, 0, 4).unwrap(),
        b"data"
    );
    std::os::unix::fs::symlink(temp.path(), root.join("outside")).unwrap();
    assert!(selected.approve_files(&[root], true).is_err());
    assert_eq!(
        selected.read_range(&files[1].handle, 0, 4).unwrap(),
        b"data",
        "failed selections preserve the previous handles"
    );
}
#[test]
fn partial_cleanup_preserves_replaced_or_externally_modified_destinations() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("output");
    let moved = root.path().join("moved");
    let mut selected = Selections::new(10);
    let file = selected.approve_download(&path).unwrap();
    selected.write_range(&file.handle, 0, b"partial").unwrap();
    fs::rename(&path, &moved).unwrap();
    fs::write(&path, b"user replacement").unwrap();
    assert!(selected.discard(&file.handle).is_err());
    assert_eq!(fs::read(&path).unwrap(), b"user replacement");
    assert_eq!(fs::read(moved).unwrap(), b"partial");
    let path = root.path().join("changed");
    let file = selected.approve_download(&path).unwrap();
    selected.write_range(&file.handle, 0, b"partial").unwrap();
    fs::write(&path, b"user edits").unwrap();
    assert!(selected.discard(&file.handle).is_err());
    assert_eq!(fs::read(path).unwrap(), b"user edits");
}

#[test]
fn selected_handles_are_scoped_revocable_and_never_contain_paths() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sample ü.txt");
    fs::write(&path, b"research").unwrap();
    let mut selected = Selections::new(1);
    let file = selected.approve_upload(&path).unwrap();
    let metadata = serde_json::to_string(&file).unwrap();
    assert!(!metadata.contains(&dir.path().to_string_lossy().to_string()));
    assert_eq!(file.name, "sample ü.txt");
    assert_eq!(file.size_bytes, "8");
    assert!(
        selected.approve_upload(&path).is_err(),
        "selection count must be bounded"
    );
    let mut second_instance = Selections::new(1);
    assert!(second_instance.read_range(&file.handle, 0, 8).is_err());
    assert_eq!(
        selected.read_range(&file.handle, 0, 8).unwrap(),
        b"research"
    );
    selected.clear();
    assert!(selected.read_range(&file.handle, 0, 8).is_err());
    assert!(selected.read_range(path.to_str().unwrap(), 0, 1).is_err());
}

#[test]
fn large_file_reads_are_bounded_and_ranges_are_checked_before_allocation() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("large.bin");
    let mut file = fs::File::create(&path).unwrap();
    let size = 10_u64 * 1024 * 1024 * 1024;
    file.set_len(size).unwrap();
    file.seek(SeekFrom::Start(size - 4)).unwrap();
    file.write_all(b"tail").unwrap();
    drop(file);
    let mut selected = Selections::new(2);
    let input = selected.approve_upload(&path).unwrap();
    assert_eq!(input.size_bytes, size.to_string());
    assert_eq!(
        selected.read_range(&input.handle, size - 4, 4).unwrap(),
        b"tail"
    );
    assert!(
        selected
            .read_range(&input.handle, 0, CHUNK_BYTES + 1)
            .is_err()
    );
    assert!(selected.read_range(&input.handle, u64::MAX, 1).is_err());
    assert!(selected.read_range(&input.handle, size, 1).is_err());
    assert_eq!(
        selected
            .read_range(&input.handle, 0, CHUNK_BYTES)
            .unwrap()
            .len(),
        CHUNK_BYTES as usize
    );
}

#[test]
fn selections_hold_the_selected_file_and_reject_changed_content_or_special_files() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("selected");
    fs::write(&path, b"original").unwrap();
    let mut selected = Selections::new(5);
    let input = selected.approve_upload(&path).unwrap();
    fs::rename(&path, dir.path().join("moved")).unwrap();
    fs::write(&path, b"replacement").unwrap();
    assert_eq!(
        selected.read_range(&input.handle, 0, 8).unwrap(),
        b"original"
    );
    fs::write(dir.path().join("moved"), b"changed length").unwrap();
    assert!(selected.read_range(&input.handle, 0, 8).is_err());
    assert!(selected.approve_upload(dir.path()).is_err());
    std::os::unix::fs::symlink(&path, dir.path().join("symlink")).unwrap();
    assert!(
        selected
            .approve_upload(&dir.path().join("symlink"))
            .is_err()
    );
}

#[test]
fn download_requires_an_approved_handle_and_does_not_overwrite_existing_files() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("download ü.bin");
    let mut selected = Selections::new(5);
    assert!(selected.write_range("made-up-handle", 0, b"data").is_err());
    let output = selected.approve_download(&path).unwrap();
    selected.write_range(&output.handle, 0, b"first").unwrap();
    assert!(selected.write_range(&output.handle, 99, b"gap").is_err());
    selected.write_range(&output.handle, 5, b" second").unwrap();
    selected.finish_download(&output.handle).unwrap();
    let mut bytes = vec![];
    fs::File::open(&path)
        .unwrap()
        .read_to_end(&mut bytes)
        .unwrap();
    assert_eq!(bytes, b"first second");
    assert!(selected.write_range(&output.handle, 12, b"late").is_err());
    assert!(selected.approve_download(&path).is_err());
    assert_eq!(fs::read(path).unwrap(), bytes);
}
