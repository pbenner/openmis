use openmis_compatibility::openbis_7_0::afs::operations::{
    Command, Inventory, Limits, Observation, Place, Plan, Step,
};
use openmis_domain::files::{Error, Kind, LogicalPath};
use serde_json::Value;
use std::collections::BTreeMap;

fn place(path: &str) -> Place {
    Place {
        owner: "owner".into(),
        path: LogicalPath::parse(path).unwrap(),
    }
}
fn observation(row: &Value) -> Observation<String> {
    let directory = row["directory"].as_bool().unwrap();
    Observation {
        kind: if directory {
            Kind::Directory
        } else {
            Kind::File
        },
        version: if directory {
            "directory".into()
        } else {
            row["sha256"].as_str().unwrap().into()
        },
        modified_unix_millis: row["modified_epoch_ms"].as_i64(),
    }
}
fn inventory(rows: &Value) -> Inventory<String> {
    let mut result: Inventory<String> = rows
        .as_array()
        .unwrap()
        .iter()
        .map(|r| (place(r["path"].as_str().unwrap()), observation(r)))
        .collect();
    result.insert(
        place("/"),
        Observation {
            kind: Kind::Directory,
            version: "root".into(),
            modified_unix_millis: None,
        },
    );
    result
}
fn visible(tree: &Inventory<String>) -> BTreeMap<Place, (Kind, String)> {
    tree.iter()
        .map(|(p, o)| {
            (
                p.clone(),
                (
                    o.kind,
                    if o.kind == Kind::Directory {
                        String::new()
                    } else {
                        o.version.clone()
                    },
                ),
            )
        })
        .collect()
}
fn apply(mut tree: Inventory<String>, plan: Plan<String>) -> Inventory<String> {
    for step in plan.into_steps() {
        match step {
            Step::MakeDirectory { target } => {
                assert!(
                    tree.insert(
                        target,
                        Observation {
                            kind: Kind::Directory,
                            version: "created".into(),
                            modified_unix_millis: None
                        }
                    )
                    .is_none()
                );
            }
            Step::Copy {
                source,
                target,
                expected,
            } => {
                let old = tree.get(&source).unwrap();
                assert_eq!(old.version, expected);
                assert_eq!(old.kind, Kind::File);
                let row = old.clone();
                assert!(tree.insert(target, row).is_none());
            }
            Step::Move {
                source,
                target,
                expected,
            } => {
                assert_eq!(tree[&source].version, expected);
                assert!(!tree.contains_key(&target));
                let children: Vec<_> = tree
                    .keys()
                    .filter(|p| source.contains(p))
                    .cloned()
                    .collect();
                for child in children {
                    let row = tree.remove(&child).unwrap();
                    let suffix = &child.path.as_str()[source.path.as_str().len()..];
                    let destination = Place {
                        owner: target.owner.clone(),
                        path: LogicalPath::parse(&format!("{}{suffix}", target.path.as_str()))
                            .unwrap(),
                    };
                    assert!(tree.insert(destination, row).is_none());
                }
            }
            Step::Remove {
                target,
                expected,
                empty_only,
            } => {
                assert_eq!(tree[&target].version, expected);
                let selected: Vec<_> = tree
                    .keys()
                    .filter(|p| target.contains(p))
                    .cloned()
                    .collect();
                if empty_only {
                    assert_eq!(selected.len(), 1);
                }
                for p in selected {
                    tree.remove(&p);
                }
            }
            Step::Replace { .. } | Step::CreateFile { .. } => {
                panic!("replacement bytes belong to transfer staging")
            }
        }
    }
    tree
}
fn limits() -> Limits {
    Limits {
        max_entries: 4096,
        max_steps: 256,
    }
}

#[test]
fn cross_owner_plans_match_native_file_and_directory_history() {
    let report: Value = serde_json::from_str(include_str!(
        "../../fixtures/files/openbis-7.0.0-afs-cross-owner.json"
    ))
    .unwrap();
    let combined = |stage: &str| {
        let mut result = Inventory::new();
        for owner in ["source", "target"] {
            let rows = &report["stages"][format!("{stage}_{owner}")];
            let rows = if rows.is_null() {
                serde_json::json!([])
            } else {
                rows.clone()
            };
            for (mut place, observation) in inventory(&rows) {
                place.owner = owner.into();
                result.insert(place, observation);
            }
        }
        result
    };
    for (before, after, directory, copy) in [
        ("initial", "file_copied", false, true),
        ("file_copied", "file_moved", false, false),
        ("file_moved", "directory_copied", true, true),
        ("directory_copied", "directory_moved", true, false),
    ] {
        let source = Place {
            owner: "source".into(),
            path: LogicalPath::parse(if directory { "/tree" } else { "/file.bin" }).unwrap(),
        };
        let target = Place {
            owner: "target".into(),
            path: LogicalPath::parse(match (directory, copy) {
                (true, true) => "/copied-tree",
                (true, false) => "/moved-tree",
                (false, true) => "/copied.bin",
                (false, false) => "/moved.bin",
            })
            .unwrap(),
        };
        let command = if copy {
            Command::Copy { source, target }
        } else {
            Command::Move { source, target }
        };
        let tree = combined(before);
        let plan =
            Plan::build(tree.clone(), command, limits(), |_| Err(Error::Unavailable)).unwrap();
        assert_eq!(
            visible(&apply(tree, plan)),
            visible(&combined(after)),
            "{before} -> {after}"
        );
    }
}

#[test]
fn plans_reproduce_recorded_native_trees_including_directory_cleanup() {
    let report: Value = serde_json::from_str(include_str!(
        "../../fixtures/files/openbis-7.0.0-afs-lifecycle.json"
    ))
    .unwrap();
    for (before, after, command) in [
        (
            "replaced",
            "copied",
            Command::Copy {
                source: place("/folder ü/value.bin"),
                target: place("/copy.bin"),
            },
        ),
        (
            "copied",
            "moved",
            Command::Move {
                source: place("/folder ü/value.bin"),
                target: place("/moved.bin"),
            },
        ),
        (
            "moved",
            "trashed",
            Command::Trash {
                source: place("/moved.bin"),
            },
        ),
        (
            "trashed",
            "restored",
            Command::Restore {
                source: place("/.afs.trash/moved.bin"),
                target: place("/restored.bin"),
            },
        ),
        (
            "restored",
            "purged",
            Command::Purge {
                source: place("/restored.bin"),
            },
        ),
        (
            "directory_created",
            "directory_moved",
            Command::Move {
                source: place("/tree"),
                target: place("/tree-moved"),
            },
        ),
        (
            "directory_moved",
            "directory_copied",
            Command::Copy {
                source: place("/tree-moved"),
                target: place("/tree-copy"),
            },
        ),
        (
            "directory_copied",
            "directory_trashed",
            Command::Trash {
                source: place("/tree-moved"),
            },
        ),
        (
            "directory_trashed",
            "directory_restored",
            Command::Restore {
                source: place("/.afs.trash/tree-moved"),
                target: place("/restored-tree"),
            },
        ),
        (
            "directory_restored",
            "directory_purged",
            Command::Purge {
                source: place("/restored-tree"),
            },
        ),
    ] {
        let tree = inventory(&report["stages"][before]);
        let plan =
            Plan::build(tree.clone(), command, limits(), |_| Err(Error::Unavailable)).unwrap();
        assert_eq!(
            visible(&apply(tree, plan)),
            visible(&inventory(&report["stages"][after])),
            "{before} -> {after}"
        );
    }
}

#[test]
fn a_plan_cannot_overwrite_escape_or_assume_missing_parents() {
    let tree = Inventory::from([
        (
            place("/"),
            Observation {
                kind: Kind::Directory,
                version: "r",
                modified_unix_millis: None,
            },
        ),
        (
            place("/a"),
            Observation {
                kind: Kind::File,
                version: "a",
                modified_unix_millis: Some(0),
            },
        ),
        (
            place("/b"),
            Observation {
                kind: Kind::File,
                version: "b",
                modified_unix_millis: Some(0),
            },
        ),
    ]);
    for (target, error) in [
        ("/b", Error::AlreadyExists),
        ("/absent/x", Error::Unavailable),
        ("/.afs/cache", Error::InvalidPath),
    ] {
        let result = Plan::build(
            tree.clone(),
            Command::Move {
                source: place("/a"),
                target: place(target),
            },
            limits(),
            |_| Err(Error::Unavailable),
        );
        assert!(matches!(result, Err(e) if e == error));
    }
    assert!(matches!(
        Plan::build(
            tree,
            Command::Trash { source: place("/") },
            limits(),
            |_| Err(Error::Unavailable)
        ),
        Err(Error::InvalidPath)
    ));
}

#[test]
fn trash_collision_and_directory_merge_plans_preserve_the_native_tree() {
    let report: Value = serde_json::from_str(include_str!(
        "../../fixtures/files/openbis-7.0.0-afs-edges.json"
    ))
    .unwrap();
    for (before, after, source, old_file) in [
        (
            "collision_incoming",
            "collision_second",
            "/collision.bin",
            "/.afs.trash/collision.bin",
        ),
        (
            "merge_incoming",
            "merge_second",
            "/merge",
            "/.afs.trash/merge/nested/same.bin",
        ),
    ] {
        let tree = inventory(&report["stages"][before]);
        let expected = inventory(&report["stages"][after]);
        let native_suffix = expected
            .keys()
            .find_map(|p| p.path.as_str().strip_prefix(&format!("{old_file}#")))
            .unwrap()
            .to_owned();
        let old_instant = tree[&place(old_file)].modified_unix_millis.unwrap();
        let plan = Plan::build(
            tree.clone(),
            Command::Trash {
                source: place(source),
            },
            limits(),
            |instant| {
                assert_eq!(
                    instant, old_instant,
                    "native names the older trash entry, not the incoming file"
                );
                Ok(native_suffix.clone())
            },
        )
        .unwrap();
        assert_eq!(
            visible(&apply(tree, plan)),
            visible(&expected),
            "{before} -> {after}"
        );
    }
}

#[test]
fn mixed_file_directory_trash_collisions_match_native_observations() {
    let report: Value = serde_json::from_str(include_str!(
        "../../fixtures/files/openbis-7.0.0-afs-kind-collisions.json"
    ))
    .unwrap();
    for label in ["older_directory", "older_file"] {
        let tree = inventory(&report["stages"][format!("{label}_before")]);
        let expected = inventory(&report["stages"][format!("{label}_after")]);
        let old_path = format!("/.afs.trash/{label}");
        let suffix = expected
            .keys()
            .filter_map(|p| p.path.as_str().strip_prefix(&format!("{old_path}#")))
            .find(|suffix| !suffix.contains('/'))
            .unwrap();
        let time = tree[&place(&old_path)].modified_unix_millis.unwrap();
        let plan = Plan::build(
            tree.clone(),
            Command::Trash {
                source: place(&format!("/{label}")),
            },
            limits(),
            |observed| {
                assert_eq!(observed, time);
                Ok(suffix.into())
            },
        )
        .unwrap();
        assert_eq!(visible(&apply(tree, plan)), visible(&expected), "{label}");
    }
}

#[test]
fn snapshots_append_version_pinned_copies_and_never_infer_the_native_timezone() {
    let report: Value = serde_json::from_str(include_str!(
        "../../fixtures/files/openbis-7.0.0-afs-lifecycle.json"
    ))
    .unwrap();
    let tree = inventory(&report["stages"]["snapshot_once"]);
    let old_snapshot = tree
        .keys()
        .find(|p| p.path.as_str().contains("/.afs.snapshots/value.bin/"))
        .unwrap()
        .clone();
    let name = old_snapshot.path.name().unwrap();
    let plan = Plan::build(
        tree.clone(),
        Command::Snapshot {
            source: place("/folder ü/value.bin"),
            at_unix_millis: 123,
        },
        limits(),
        |instant| {
            assert_eq!(instant, 123);
            Ok(name.into())
        },
    )
    .unwrap();
    let after = apply(tree.clone(), plan);
    let target = place(&format!("{}_2", old_snapshot.path.as_str()));
    assert_eq!(
        after[&target].version,
        tree[&place("/folder ü/value.bin")].version
    );
    assert_eq!(after[&old_snapshot].version, tree[&old_snapshot].version);
    assert!(matches!(
        Plan::build(
            tree.clone(),
            Command::Snapshot {
                source: place("/folder ü"),
                at_unix_millis: 123
            },
            limits(),
            |_| Ok(name.into())
        ),
        Err(Error::NotFile)
    ));
    assert!(matches!(
        Plan::build(
            tree,
            Command::Snapshot {
                source: place("/folder ü/value.bin"),
                at_unix_millis: 123
            },
            limits(),
            |_| Ok("../invented".into())
        ),
        Err(Error::InvalidVersion)
    ));
}

#[test]
fn replacement_clears_derived_caches_and_move_copies_them_across_owners() {
    let directory = Observation {
        kind: Kind::Directory,
        version: "directory".into(),
        modified_unix_millis: None,
    };
    let file = |value: &str| Observation {
        kind: Kind::File,
        version: value.into(),
        modified_unix_millis: Some(0),
    };
    let target = Place {
        owner: "other-owner".into(),
        path: LogicalPath::parse("/moved").unwrap(),
    };
    let root = Place {
        owner: target.owner.clone(),
        path: LogicalPath::parse("/").unwrap(),
    };
    let mut tree = Inventory::from([
        (place("/"), directory.clone()),
        (place("/.afs"), directory.clone()),
        (place("/file"), file("content")),
        (place("/.afs/file-hash.md5"), file("hash")),
        (place("/.afs/file-preview.jpg"), file("preview")),
        (root, directory),
    ]);
    let plan = Plan::build(
        tree.clone(),
        Command::Replace {
            source: place("/file"),
        },
        limits(),
        |_| Err(Error::Unavailable),
    )
    .unwrap();
    assert_eq!(plan.steps().len(), 3);
    assert!(matches!(plan.steps()[0], Step::Replace { .. }));
    assert!(plan.steps()[1..].iter().all(|s| matches!(
        s,
        Step::Remove {
            empty_only: false,
            ..
        }
    )));
    let plan = Plan::build(
        tree.clone(),
        Command::Move {
            source: place("/file"),
            target: target.clone(),
        },
        limits(),
        |_| Err(Error::Unavailable),
    )
    .unwrap();
    tree = apply(tree, plan);
    assert!(!tree.contains_key(&place("/file")));
    assert!(!tree.contains_key(&place("/.afs/file-hash.md5")));
    assert_eq!(tree[&target].version, "content");
    for (name, value) in [("moved-hash.md5", "hash"), ("moved-preview.jpg", "preview")] {
        let key = Place {
            owner: target.owner.clone(),
            path: LogicalPath::parse(&format!("/.afs/{name}")).unwrap(),
        };
        assert_eq!(tree[&key].version, value);
    }
}

#[test]
fn budgets_and_incomplete_inventories_do_not_return_partial_plans() {
    let report: Value = serde_json::from_str(include_str!(
        "../../fixtures/files/openbis-7.0.0-afs-lifecycle.json"
    ))
    .unwrap();
    let mut tree = inventory(&report["stages"]["directory_created"]);
    let command = Command::Copy {
        source: place("/tree"),
        target: place("/copy-tree"),
    };
    for limits in [
        Limits {
            max_entries: tree.len(),
            max_steps: 256,
        },
        Limits {
            max_entries: 4096,
            max_steps: 1,
        },
    ] {
        assert!(matches!(
            Plan::build(tree.clone(), command.clone(), limits, |_| Err(
                Error::Unavailable
            )),
            Err(Error::Capacity)
        ));
    }
    tree.remove(&place("/tree/nested"));
    assert!(matches!(
        Plan::build(tree, command, limits(), |_| Err(Error::Unavailable)),
        Err(Error::Unavailable)
    ));
}

#[test]
fn new_uploads_create_missing_parents_once_and_never_overwrite_existing_files() {
    let empty = inventory(&serde_json::json!([]));
    let commands = [
        Command::CreateFile {
            target: place("/folder ü/nested/a"),
        },
        Command::CreateFile {
            target: place("/folder ü/nested/b"),
        },
    ];
    let plan = Plan::build_many(
        empty.clone(),
        commands.clone(),
        limits(),
        |_| unreachable!(),
    )
    .unwrap();
    assert_eq!(plan.steps().len(), 4);
    assert!(matches!(&plan.steps()[0],Step::MakeDirectory{target} if target==&place("/folder ü")));
    assert!(
        matches!(&plan.steps()[1],Step::MakeDirectory{target} if target==&place("/folder ü/nested"))
    );
    assert!(
        matches!(&plan.steps()[2],Step::CreateFile{target} if target==&place("/folder ü/nested/a"))
    );
    for targets in [["/a", "/a"], ["/a", "/a/child"], ["/a/child", "/a"]] {
        assert!(
            Plan::build_many(
                empty.clone(),
                targets.map(|p| Command::CreateFile { target: place(p) }),
                limits(),
                |_| unreachable!()
            )
            .is_err()
        );
    }
    for path in [
        "/",
        "/.afs/file",
        "/dir/.afs.snapshots/file/version",
        "/dir/../escape",
    ] {
        let result = LogicalPath::parse(path)
            .map(|path| Command::CreateFile {
                target: Place {
                    owner: "owner".into(),
                    path,
                },
            })
            .and_then(|command| {
                Plan::build(empty.clone(), command, limits(), |_| unreachable!()).map(|_| ())
            });
        assert!(result.is_err(), "{path}");
    }
    assert!(matches!(
        Plan::build_many(
            empty,
            commands,
            Limits {
                max_entries: 4,
                max_steps: 256
            },
            |_| unreachable!()
        ),
        Err(Error::Capacity)
    ));
}
