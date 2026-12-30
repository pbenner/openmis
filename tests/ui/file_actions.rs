use super::*;
use openmis_contracts::values::Presence;
use openmis_ui::files::command::{Command, Outcome};
use serde_json::json;

fn file() -> dto::EntityFile {
    dto::EntityFile::from_json(&json!({"id":"file-one","revision":"file:1","owner":{"kind":"objects","id":"owner"},"parent_id":null,"name":"測定.txt","logical_path":"測定.txt","kind":"file","version":"content:1","state":"active"}).to_string()).unwrap()
}
fn operation(name: &str, result: dto::OperationResult) -> dto::Operation {
    dto::Operation::from_json(&json!({"id":"operation-one","revision":"operation:1","operation_id":name,"state":"completed","accepted_at":"2026-12-29T10:00:00Z","updated_at":"2026-12-29T10:00:00Z","cancellable":false,"result":result}).to_string()).unwrap()
}
#[test]
fn retiring_snapshot_labels_is_distinct_from_purging_native_file_versions() {
    let snapshot=dto::Snapshot::from_json(&json!({"id":"snapshot-one","revision":"snapshot:1","owner":{"kind":"objects","id":"owner"},"label":"Before change","created":{"actor_id":null,"at":null},"file_count":"9007199254740993"}).to_string()).unwrap();
    let command = Command::RetireSnapshot(snapshot);
    let mut result = dto::DeletionResult {
        target_type: "snapshot".into(),
        target_id: dto::Id("snapshot-one".into()),
        purged: false,
    };
    let op = operation(
        command.operation(),
        dto::OperationResult::Deletion {
            value: Box::new(result.clone()),
        },
    );
    assert!(matches!(command.accepted(&op), Some(Outcome::Deleted(_))));
    result.purged = true;
    assert!(
        command
            .accepted(&operation(
                command.operation(),
                dto::OperationResult::Deletion {
                    value: Box::new(result)
                }
            ))
            .is_none()
    );
    let command = Command::Purge(file());
    let mut result = dto::DeletionResult {
        target_type: "entity_file".into(),
        target_id: dto::Id("file-one".into()),
        purged: true,
    };
    assert!(
        command
            .accepted(&operation(
                command.operation(),
                dto::OperationResult::Deletion {
                    value: Box::new(result.clone())
                }
            ))
            .is_some()
    );
    result.purged = false;
    assert!(
        command
            .accepted(&operation(
                command.operation(),
                dto::OperationResult::Deletion {
                    value: Box::new(result)
                }
            ))
            .is_none()
    );
}
#[test]
fn file_receipts_require_completed_matching_effects_and_annotations_preserve_content_version() {
    let file = file();
    let command = Command::Annotate {
        file: file.clone(),
        input: dto::UpdateEntityFileRequest {
            description: Presence::Present("Visible only in OpenMIS".into()),
            metadata: Presence::Missing,
        },
    };
    let mut updated = file.clone();
    updated.description = Presence::Present("Visible only in OpenMIS".into());
    updated.revision = dto::Revision("file:2".into());
    let mut op = operation(
        command.operation(),
        dto::OperationResult::EntityFile {
            value: Box::new(updated.clone()),
        },
    );
    assert!(command.accepted(&op).is_some());
    op.state = dto::OperationState::Committing;
    assert!(command.accepted(&op).is_none());
    updated.version = dto::Revision("unexpected-replacement".into());
    assert!(
        command
            .accepted(&operation(
                command.operation(),
                dto::OperationResult::EntityFile {
                    value: Box::new(updated)
                }
            ))
            .is_none()
    );
    let command = Command::Trash(file.clone());
    assert!(
        command
            .accepted(&operation(
                command.operation(),
                dto::OperationResult::EntityFile {
                    value: Box::new(file.clone())
                }
            ))
            .is_none()
    );
    let mut trashed = file;
    trashed.state = dto::EntityFileState::Trashed;
    trashed.owner.id = dto::Id("unrelated-owner".into());
    assert!(
        command
            .accepted(&operation(
                command.operation(),
                dto::OperationResult::EntityFile {
                    value: Box::new(trashed)
                }
            ))
            .is_none()
    );
}

#[test]
fn file_names_and_snapshot_labels_give_early_feedback_without_normalizing_unicode() {
    use openmis_ui::files::{input_name, snapshot_label};
    assert!(input_name("measurement ü 測定.txt").is_ok());
    for value in ["", ".", "..", "folder/name", "line\nname"] {
        assert!(input_name(value).is_err());
    }
    assert!(snapshot_label("Before change ü").is_ok());
    assert!(snapshot_label("").is_err());
    assert!(snapshot_label(&"ü".repeat(257)).is_err());
    let source = file();
    let command = Command::Move {
        file: source.clone(),
        input: dto::MoveCopyFileRequest {
            destination_owner: source.owner.clone(),
            destination_parent_id: source.parent_id.clone(),
            name: Presence::Present(source.name.clone()),
        },
        copy: true,
    };
    assert!(
        command
            .accepted(&operation(
                command.operation(),
                dto::OperationResult::EntityFile {
                    value: Box::new(source)
                }
            ))
            .is_none()
    );
}
