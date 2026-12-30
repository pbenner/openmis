use openmis_domain::{
    entities::{Modification, mutations::RecordClass},
    files::{
        Action, Availability, Entry, Error, Kind, LogicalPath, Owner, State, StorageClass, Target,
        Version,
    },
    snapshots::{Limits, Snapshot, SnapshotEntry},
};

fn file(path: &str) -> Entry {
    Entry {
        id: "file-id".into(),
        revision: "revision-one".into(),
        owner: Owner {
            kind: RecordClass::Object,
            id: "owner".into(),
        },
        path: LogicalPath::parse(path).unwrap(),
        kind: Kind::File,
        storage_class: StorageClass::MutableEntity,
        state: State::Active,
        availability: Availability::Available,
        version: Version {
            token: "opaque:version".into(),
            storage_reference: "private-native-reference".into(),
            size_bytes: Some(3),
        },
        modified: Modification {
            actor_id: None,
            at_unix_micros: None,
        },
    }
}
fn target(path: &str) -> Target {
    Target {
        owner: file("/a").owner,
        path: LogicalPath::parse(path).unwrap(),
        exists: false,
        parent_available: true,
        parent_is_directory: true,
    }
}

#[test]
fn logical_paths_are_exact_owner_relative_names_not_host_paths() {
    let path = LogicalPath::parse("/folder ü/a%2Fb.txt").unwrap();
    assert_eq!(path.as_str(), "/folder ü/a%2Fb.txt");
    assert_eq!(path.name(), Some("a%2Fb.txt"));
    assert_eq!(path.parent().unwrap().as_str(), "/folder ü");
    assert!(LogicalPath::parse("/").unwrap().parent().is_none());
    for path in [
        "", "relative", "//a", "/a/", "/a//b", "/a/../b", "/./b", "/a\0b", "/a\nb", "/a\\b",
    ] {
        assert_eq!(
            LogicalPath::parse(path),
            Err(Error::InvalidPath),
            "{path:?}"
        );
    }
    assert_ne!(
        LogicalPath::parse("/é").unwrap(),
        LogicalPath::parse("/e\u{301}").unwrap()
    );
    let a = LogicalPath::parse("/a").unwrap();
    assert!(a.contains(&LogicalPath::parse("/a/b").unwrap()));
    assert!(!a.contains(&LogicalPath::parse("/ab").unwrap()));
    assert!(LogicalPath::parse("/").unwrap().contains(&a));
    assert_eq!(a.join(""), Err(Error::InvalidPath));
    assert_eq!(a.join("../b"), Err(Error::InvalidPath));
}

#[test]
fn immutable_datasets_cannot_use_any_mutation_route() {
    let mut entry = file("/a");
    entry.storage_class = StorageClass::RegisteredDataset;
    for action in [
        Action::Metadata,
        Action::Replace,
        Action::Move,
        Action::Copy,
        Action::Trash,
        Action::Restore,
        Action::Purge,
        Action::Snapshot,
    ] {
        assert_eq!(
            entry.check_change("revision-one", action, Some(&target("/b"))),
            Err(Error::Immutable)
        );
    }
}

#[test]
fn revisions_availability_lifecycle_and_entry_kind_are_independent() {
    let mut entry = file("/a");
    assert_eq!(
        entry.check_change("old", Action::Replace, None),
        Err(Error::StaleRevision)
    );
    entry.availability = Availability::Unavailable;
    assert_eq!(
        entry.check_change("revision-one", Action::Replace, None),
        Err(Error::Unavailable)
    );
    assert_eq!(entry.state, State::Active);
    entry.availability = Availability::Available;
    assert_eq!(
        entry.check_change("revision-one", Action::Restore, Some(&target("/b"))),
        Err(Error::InvalidState)
    );
    entry.state = State::Trashed;
    assert_eq!(
        entry.check_change("revision-one", Action::Replace, None),
        Err(Error::InvalidState)
    );
    assert!(
        entry
            .check_change("revision-one", Action::Restore, Some(&target("/b")))
            .is_ok()
    );
    assert!(
        entry
            .check_change("revision-one", Action::Purge, None)
            .is_ok()
    );
    entry.state = State::Active;
    entry.kind = Kind::Directory;
    entry.version.size_bytes = None;
    assert_eq!(
        entry.check_change("revision-one", Action::Replace, None),
        Err(Error::NotFile)
    );
}

#[test]
fn destination_checks_do_not_overwrite_or_move_a_directory_into_itself() {
    let mut entry = file("/a");
    entry.kind = Kind::Directory;
    entry.version.size_bytes = None;
    for path in ["/a", "/a/b"] {
        assert_eq!(
            entry.check_change("revision-one", Action::Move, Some(&target(path))),
            Err(Error::Cycle)
        );
    }
    assert!(
        entry
            .check_change("revision-one", Action::Move, Some(&target("/ab")))
            .is_ok()
    );
    let mut destination = target("/b");
    destination.exists = true;
    assert_eq!(
        entry.check_change("revision-one", Action::Copy, Some(&destination)),
        Err(Error::AlreadyExists)
    );
    destination.exists = false;
    destination.parent_is_directory = false;
    assert_eq!(
        entry.check_change("revision-one", Action::Move, Some(&destination)),
        Err(Error::NotDirectory)
    );
    destination.parent_is_directory = true;
    destination.parent_available = false;
    assert_eq!(
        entry.check_change("revision-one", Action::Move, Some(&destination)),
        Err(Error::Unavailable)
    );
    assert_eq!(
        entry.check_change("revision-one", Action::Move, None),
        Err(Error::InvalidTarget)
    );
    assert_eq!(
        entry.check_change("revision-one", Action::Trash, Some(&target("/b"))),
        Err(Error::InvalidTarget)
    );
}

fn snapshot_entry(path: &str) -> SnapshotEntry {
    let entry = file(path);
    SnapshotEntry {
        owner: entry.owner,
        logical_path: entry.path,
        file_id: format!("file:{path}"),
        version: entry.version,
    }
}
fn snapshot(entries: Vec<SnapshotEntry>, limits: Limits) -> Result<Snapshot, Error> {
    Snapshot::new(
        "snapshot".into(),
        file("/a").owner,
        "Run ü".into(),
        Modification {
            actor_id: None,
            at_unix_micros: None,
        },
        entries,
        limits,
    )
}

#[test]
fn snapshot_manifest_pins_exact_versions_without_inventing_native_attribution() {
    let mut input = vec![snapshot_entry("/a")];
    let result = snapshot(
        input.clone(),
        Limits {
            max_entries: 2,
            max_manifest_bytes: 4096,
        },
    )
    .unwrap();
    input[0].version.token = "later".into();
    assert_eq!(result.entries()[0].version.token, "opaque:version");
    assert_eq!(result.created().actor_id, None);
    assert_eq!(result.label(), "Run ü");
    assert_eq!(result.total_bytes(), 3);
    assert_eq!(
        result.entries()[0].version.storage_reference,
        "private-native-reference"
    );
}

#[test]
fn snapshot_manifest_rejects_mixed_owners_duplicates_paths_and_budgets() {
    let limits = Limits {
        max_entries: 2,
        max_manifest_bytes: 4096,
    };
    assert_eq!(
        snapshot(vec![snapshot_entry("/a"), snapshot_entry("/a")], limits).unwrap_err(),
        Error::Duplicate
    );
    assert_eq!(
        snapshot(vec![snapshot_entry("/a"), snapshot_entry("/a/b")], limits).unwrap_err(),
        Error::InvalidPath
    );
    let mut foreign = snapshot_entry("/b");
    foreign.owner.id = "another".into();
    assert_eq!(
        snapshot(vec![foreign], limits).unwrap_err(),
        Error::InvalidOwner
    );
    assert_eq!(
        snapshot(
            vec![snapshot_entry("/a")],
            Limits {
                max_entries: 0,
                ..limits
            }
        )
        .unwrap_err(),
        Error::Capacity
    );
    assert_eq!(
        snapshot(
            vec![snapshot_entry("/a")],
            Limits {
                max_manifest_bytes: 1,
                ..limits
            }
        )
        .unwrap_err(),
        Error::Capacity
    );
    assert!(snapshot(vec![], limits).is_ok());
    let mut unpinned = snapshot_entry("/a");
    unpinned.version.token.clear();
    assert_eq!(
        snapshot(vec![unpinned], limits).unwrap_err(),
        Error::InvalidVersion
    );
    let mut missing_size = snapshot_entry("/a");
    missing_size.version.size_bytes = None;
    assert_eq!(
        snapshot(vec![missing_size], limits).unwrap_err(),
        Error::InvalidVersion
    );
    let mut huge = snapshot_entry("/a");
    huge.version.size_bytes = Some(u64::MAX);
    assert_eq!(
        snapshot(vec![huge, snapshot_entry("/b")], limits).unwrap_err(),
        Error::Capacity
    );
}
