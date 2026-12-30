use openmis_compatibility::openbis_7_0::afs::{
    Area, HistoryEffect, classify, history_effect, snapshot_directory, validate_destination,
};
use openmis_domain::{
    entities::{Modification, mutations::RecordClass},
    files::{
        Action, Availability, Entry, Error, Kind, LogicalPath, Owner, State, StorageClass, Target,
        Version,
    },
};

fn path(s: &str) -> LogicalPath {
    LogicalPath::parse(s).unwrap()
}

#[test]
fn new_owner_layout_matches_the_recorded_native_location() {
    use openmis_compatibility::openbis_7_0::afs::initial_location;
    let report: serde_json::Value = serde_json::from_str(include_str!(
        "../../fixtures/files/openbis-7.0.0-afs-catalog.json"
    ))
    .unwrap();
    let owner = report["owner"].as_str().unwrap();
    let location = report["catalog"]["created"]["physical"][0]["location"]
        .as_str()
        .unwrap();
    let store = location.split('/').next().unwrap();
    assert_eq!(initial_location(store, owner).unwrap(), location);
    for (store, owner) in [("../store", "owner"), ("store", "../owner"), ("", "owner")] {
        assert_eq!(initial_location(store, owner), Err(Error::InvalidPath));
    }
}

#[test]
fn native_snapshot_layout_is_relative_to_the_source_parent_even_in_trash() {
    for (source, directory) in [
        ("/a.bin", "/.afs.snapshots/a.bin"),
        ("/nested ü/a.bin", "/nested ü/.afs.snapshots/a.bin"),
        ("/.afs.trash/a.bin", "/.afs.trash/.afs.snapshots/a.bin"),
    ] {
        assert_eq!(snapshot_directory(&path(source)).unwrap(), path(directory));
        assert_eq!(
            classify(&path(&format!("{directory}/2026_12_29_07_35_12_001"))).unwrap(),
            Area::Snapshot {
                source: path(source),
                native_name: "2026_12_29_07_35_12_001".into()
            }
        );
    }
    assert_eq!(classify(&path("/a")).unwrap(), Area::Active);
    assert_eq!(classify(&path("/.afs.trash/a")).unwrap(), Area::Trash);
    assert_eq!(classify(&path("/a/.afs/cache")).unwrap(), Area::Reserved);
    assert_eq!(
        classify(&path("/a/.afs.snapshots")).unwrap(),
        Area::Reserved
    );
    assert_eq!(snapshot_directory(&path("/")), Err(Error::InvalidPath));
}

#[test]
fn destinations_respect_native_reserved_paths_without_decoding_or_case_folding() {
    for p in [
        "/.afs.trash/file",
        "/nested/.afs.snapshots/file",
        "/prefix.afs.snapshots.suffix",
        "/a/.afs/cache",
    ] {
        assert_eq!(
            validate_destination(&path(p)),
            Err(Error::InvalidPath),
            "{p}"
        );
    }
    for p in ["/ordinary ü", "/.AFS.SNAPSHOTS", "/a%2Fb"] {
        assert!(validate_destination(&path(p)).is_ok());
    }
}

#[test]
fn native_history_effects_differ_for_file_and_directory_copy_and_purge() {
    assert_eq!(
        history_effect(Kind::File, Action::Replace),
        Ok(HistoryEffect::Preserve)
    );
    assert_eq!(
        history_effect(Kind::File, Action::Copy),
        Ok(HistoryEffect::CurrentFileOnly)
    );
    assert_eq!(
        history_effect(Kind::Directory, Action::Copy),
        Ok(HistoryEffect::CopySubtree)
    );
    for kind in [Kind::File, Kind::Directory] {
        for action in [Action::Move, Action::Trash, Action::Restore] {
            assert_eq!(history_effect(kind, action), Ok(HistoryEffect::Relocate));
        }
        assert_eq!(
            history_effect(kind, Action::Purge),
            Ok(HistoryEffect::Discard)
        );
    }
    assert_eq!(
        history_effect(Kind::File, Action::Snapshot),
        Ok(HistoryEffect::AppendCopy)
    );
    assert_eq!(
        history_effect(Kind::Directory, Action::Snapshot),
        Err(Error::NotFile)
    );
    assert_eq!(
        history_effect(Kind::File, Action::Metadata),
        Err(Error::Unsupported)
    );
}

#[test]
fn native_rules_recheck_the_canonical_area_before_producing_history_effects() {
    use openmis_compatibility::openbis_7_0::afs::check_change;
    let mut file = Entry {
        id: "file".into(),
        revision: "revision".into(),
        owner: Owner {
            kind: RecordClass::Object,
            id: "owner".into(),
        },
        path: path("/.afs.trash/value.bin"),
        kind: Kind::File,
        storage_class: StorageClass::MutableEntity,
        state: State::Trashed,
        availability: Availability::Available,
        version: Version {
            token: "opaque".into(),
            storage_reference: "private".into(),
            size_bytes: Some(0),
        },
        modified: Modification {
            actor_id: None,
            at_unix_micros: None,
        },
    };
    let mut destination = Target {
        owner: file.owner.clone(),
        path: path("/restored.bin"),
        exists: false,
        parent_available: true,
        parent_is_directory: true,
    };
    assert_eq!(
        check_change(&file, "revision", Action::Restore, Some(&destination)),
        Ok(HistoryEffect::Relocate)
    );
    destination.path = path("/.afs.snapshots/file/forged");
    assert_eq!(
        check_change(&file, "revision", Action::Restore, Some(&destination)),
        Err(Error::InvalidPath)
    );
    file.state = State::Active;
    assert_eq!(
        check_change(&file, "revision", Action::Replace, None),
        Err(Error::InvalidState)
    );
    file.path = path("/.afs.snapshots/value.bin/version");
    assert_eq!(
        check_change(&file, "revision", Action::Replace, None),
        Err(Error::Immutable)
    );
    file.path = path("/value.bin");
    assert_eq!(
        check_change(&file, "revision", Action::Metadata, None),
        Err(Error::Unsupported)
    );
    assert_eq!(
        check_change(&file, "stale", Action::Replace, None),
        Err(Error::StaleRevision)
    );
}
