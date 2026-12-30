use super::*;
use openmis_coordination::operation::RequestIdentity;
use serde_json::json;
use std::collections::BTreeMap;

fn request(operation: &str, target: &str, payload: Value) -> OperationRequest {
    OperationRequest {
        principal: "actor".into(),
        idempotency_key: "file-command-test-key".into(),
        identity: RequestIdentity {
            operation_id: operation.into(),
            target: target.into(),
            payload,
            preconditions: if operation == "create_directory" {
                BTreeMap::new()
            } else {
                BTreeMap::from([(target.into(), "revision".into())])
            },
        },
    }
}
#[test]
fn commands_preserve_explicit_restore_destination_and_unicode_names() {
    for (payload, kind) in [
        (json!({}), 0),
        (json!({"destination_parent_id":null}), 1),
        (json!({"destination_parent_id":"folder"}), 2),
    ] {
        let command =
            FileCommand::parse(&request("restore_entity_file", "entity-file:file", payload))
                .unwrap();
        assert!(matches!(
            (command, kind),
            (
                FileCommand::Restore {
                    parent: RestoreParent::Original,
                    ..
                },
                0
            ) | (
                FileCommand::Restore {
                    parent: RestoreParent::Root,
                    ..
                },
                1
            ) | (
                FileCommand::Restore {
                    parent: RestoreParent::Directory(_),
                    ..
                },
                2
            )
        ));
    }
    let directory =
        json!({"owner":{"kind":"objects","id":"id:ü"},"parent_id":null,"name":"測定 ü"});
    let FileCommand::Directory { name, owner, .. } = FileCommand::parse(&request(
        "create_directory",
        "afs-owner:objects:5:id:ü",
        directory,
    ))
    .unwrap() else {
        panic!("directory")
    };
    assert_eq!(name, "測定 ü");
    assert_eq!(owner.id, "id:ü");
    assert!(owner_target("afs-owner:objects:4:id:ü").is_err());
}
#[test]
fn writes_reject_native_paths_invalid_metadata_and_unbound_revisions() {
    for name in ["", "..", "a/b", ".afs", ".afs.trash", "x.afs.snapshots.y"] {
        assert!(
            FileCommand::parse(&request(
                "create_directory",
                "afs-owner:objects:1:x",
                json!({"owner":{"kind":"objects","id":"x"},"parent_id":null,"name":name})
            ))
            .is_err(),
            "{name}"
        );
    }
    for value in [
        json!({}),
        json!({"metadata":"[]"}),
        json!({"metadata":"{\"a\":\"\\u0000\"}"}),
        json!({"description":null}),
        json!({"description":"ok","path":"/secret"}),
    ] {
        assert!(
            FileCommand::parse(&request("update_entity_file", "entity-file:file", value)).is_err()
        );
    }
    let update = request(
        "update_entity_file",
        "entity-file:file",
        json!({"description":"","metadata":"{}"}),
    );
    let FileCommand::Annotation { patch, .. } = FileCommand::parse(&update).unwrap() else {
        panic!("annotation")
    };
    assert_eq!(patch.description.as_deref(), Some(""));
    assert_eq!(patch.metadata, Some(json!({})));
    let mut stale = update;
    stale.identity.preconditions = BTreeMap::from([("different-file".into(), "revision".into())]);
    assert!(matches!(
        FileCommand::parse(&stale),
        Err(CoordinatorError::Precondition)
    ));
    assert!(
        FileCommand::parse(&request("delete_snapshot", "entity-file:file", json!({}))).is_err()
    );
    assert!(
        FileCommand::parse(&request(
            "trash_entity_file",
            "entity-file:file",
            json!({"purge":true})
        ))
        .is_err()
    );
}
