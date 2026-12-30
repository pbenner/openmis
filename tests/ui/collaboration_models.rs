use super::*;
use openmis_contracts::values::Presence;
use openmis_ui::{
    history,
    lifecycle::{Action, Command, Outcome},
};
use serde_json::json;

fn record(kind: &str, lifecycle: &str) -> dto::Entity {
    dto::Entity::from_json(&json!({"id":"record/ü","kind":kind,"code":"S1","revision":"observed:7","properties":{},"lifecycle":lifecycle}).to_string()).unwrap()
}
fn operation(name: &str, result: dto::OperationResult) -> dto::Operation {
    dto::Operation::from_json(&json!({"id":"operation","revision":"operation:1","operation_id":name,"state":"completed","accepted_at":"2026-12-30T00:00:00Z","updated_at":"2026-12-30T00:00:00Z","cancellable":false,"result":result}).to_string()).unwrap()
}
#[test]
fn lifecycle_outcomes_require_completed_matching_native_effects() {
    for (kind, purged) in [
        ("spaces", true),
        ("projects", true),
        ("objects", false),
        ("collections", false),
        ("datasets", false),
    ] {
        let command = Command::new(record(kind, "active"), Action::Delete).unwrap();
        let result = dto::OperationResult::Deletion {
            value: Box::new(dto::DeletionResult {
                target_type: kind.into(),
                target_id: dto::Id("record/ü".into()),
                purged,
            }),
        };
        let mut op = operation(command.operation(), result);
        assert!(matches!(command.accepted(&op), Some(Outcome::Deleted(_))));
        op.state = dto::OperationState::Recovering;
        op.result = Presence::Missing;
        assert!(command.accepted(&op).is_none());
        let wrong = dto::OperationResult::Deletion {
            value: Box::new(dto::DeletionResult {
                target_type: kind.into(),
                target_id: dto::Id("record/ü".into()),
                purged: !purged,
            }),
        };
        assert!(
            command
                .accepted(&operation(command.operation(), wrong))
                .is_none()
        );
    }
    let command = Command::new(record("objects", "trashed"), Action::Restore).unwrap();
    for state in ["trashed", "active"] {
        let op = operation(
            command.operation(),
            dto::OperationResult::Entity {
                value: Box::new(record("objects", state)),
            },
        );
        assert_eq!(command.accepted(&op).is_some(), state == "active");
    }
    assert!(Command::new(record("spaces", "active"), Action::Restore).is_err());
    assert!(Command::new(record("objects", "trashed"), Action::Delete).is_err());
}
#[test]
fn native_history_intervals_preserve_values_without_inventing_change_events() {
    let entry=dto::HistoryEntry::from_json(&json!({"id":"history","entity":{"kind":"objects","id":"record/ü"},"actor_id":null,"at":"2026-12-30T00:00:00Z","action":"native_property_interval","changes":[],"native_metadata":r#"{"representation":"validity_interval","valid_from":"2026-12-30T00:00:00Z","valid_until":null,"state":{"code":"COUNTS","datatype":"ARRAY_INTEGER","value":{"kind":"native_array","values":[9007199254740993,null,""]}}}"#}).to_string()).unwrap();
    let details = history::details(&entry).unwrap().unwrap();
    assert_eq!(
        details.interval,
        Some(("2026-12-30T00:00:00Z".into(), None))
    );
    let value = &details
        .values
        .iter()
        .find(|(label, _)| label == "Stored value")
        .unwrap()
        .1;
    assert!(value.contains("9007199254740993") && value.contains("null") && value.contains("\"\""));
    assert!(entry.changes.is_empty());
    assert!(
        details
            .values
            .iter()
            .all(|(label, _)| !matches!(label.as_str(), "Before" | "After"))
    );
}
#[test]
fn redacted_history_never_reveals_a_related_identifier_or_annotations() {
    let entry=dto::HistoryEntry::from_json(&json!({"id":"history","entity":{"kind":"objects","id":"record/ü"},"actor_id":null,"at":"2026-12-30T00:00:00Z","action":"native_relationship_interval","changes":[],"native_metadata":json!({"representation":"validity_interval","valid_from":"2026-12-30T00:00:00Z","valid_until":null,"state":{"relation":"PARENT","redacted":true,"related_id":"must-not-render","annotations_json":"private-annotation"}}).to_string()}).to_string()).unwrap();
    let details = history::details(&entry).unwrap().unwrap();
    assert!(!format!("{:?}", details.values).contains("must-not-render"));
    assert!(!format!("{:?}", details.values).contains("private-annotation"));
}
#[test]
fn missing_history_values_are_not_rendered_as_recorded_nulls() {
    for (kind, key) in [
        ("native_array", "values"),
        ("object", "id"),
        ("native_text", "value"),
    ] {
        for present in [false, true] {
            let mut value = json!({"kind":kind});
            if present {
                value[key] = serde_json::Value::Null;
            }
            let entry = dto::HistoryEntry::from_json(&json!({"id":"history","entity":{"kind":"objects","id":"record/ü"},"actor_id":null,"at":"2026-12-30T00:00:00Z","action":"native_property_interval","changes":[],"native_metadata":json!({"representation":"validity_interval","valid_from":"2026-12-30T00:00:00Z","valid_until":null,"state":{"value":value}}).to_string()}).to_string()).unwrap();
            let result = history::details(&entry);
            if present {
                assert_eq!(
                    result.unwrap().unwrap().values,
                    vec![("Stored value".into(), "null".into())]
                );
            } else {
                assert!(result.is_err());
            }
        }
    }
}
#[test]
fn archive_noops_report_actual_availability_and_unavailable_results_never_report_success() {
    for action in [Action::Archive, Action::Unarchive] {
        let command = Command::new(record("datasets", "available"), action).unwrap();
        let mut op = operation(
            command.operation(),
            dto::OperationResult::Entity {
                value: Box::new(record("datasets", "available")),
            },
        );
        let message = command.accepted(&op).unwrap().message();
        assert!(message.contains("Current availability: available"));
        assert!(!message.contains("archived"));
        op.result = Presence::Missing;
        assert!(command.accepted(&op).is_none());
        let mut other = record("datasets", "available");
        other.id.0 = "another-record".into();
        op.result = Presence::Present(dto::OperationResult::Entity {
            value: Box::new(other),
        });
        assert!(command.accepted(&op).is_none());
    }
}
#[tokio::test]
async fn restore_transport_preserves_revision_without_inventing_a_reason_or_destination() {
    let response = operation(
        "restore_entity",
        dto::OperationResult::Entity {
            value: Box::new(record("objects", "active")),
        },
    );
    let fixture = Arc::new(Fixture {
        requests: Mutex::new(vec![]),
        responses: Mutex::new(VecDeque::from([HttpResponse {
            status: 202,
            headers: BTreeMap::new(),
            body: response.to_json().unwrap(),
        }])),
    });
    let client = Client::new(endpoint("/alternate/api/v1/"), fixture.clone());
    Command::new(record("objects", "trashed"), Action::Restore)
        .unwrap()
        .send(&client, "restore-intent-key")
        .await
        .unwrap();
    let requests = fixture.requests.lock().unwrap();
    assert_eq!(requests[0].method, "POST");
    assert!(
        requests[0]
            .url
            .ends_with("/entities/objects/record%2F%C3%BC/restore")
    );
    assert_eq!(requests[0].headers["if-match"], "\"observed:7\"");
    assert_eq!(requests[0].body.as_deref(), Some("{}"));
}
#[tokio::test]
async fn lifecycle_transport_retains_exact_preconditions_and_uses_bodyless_deletion() {
    let pending = r#"{"id":"operation","revision":"q:1","operation_id":"delete_entity","state":"queued","accepted_at":"2026-12-30T00:00:00Z","updated_at":"2026-12-30T00:00:00Z","cancellable":true}"#;
    let fixture = Arc::new(Fixture {
        requests: Mutex::new(vec![]),
        responses: Mutex::new(VecDeque::from([
            HttpResponse {
                status: 202,
                headers: BTreeMap::new(),
                body: pending.into(),
            },
            HttpResponse {
                status: 202,
                headers: BTreeMap::new(),
                body: pending.into(),
            },
        ])),
    });
    let client = Client::new(endpoint("/alternate/api/v1/"), fixture.clone());
    let command = Command::new(record("objects", "active"), Action::Delete).unwrap();
    for _ in 0..2 {
        assert_eq!(
            command
                .send(&client, "same-delete-intent")
                .await
                .unwrap()
                .state,
            dto::OperationState::Queued
        );
    }
    let requests = fixture.requests.lock().unwrap();
    assert_eq!(requests.len(), 2);
    for request in requests.iter() {
        assert_eq!(request.method, "DELETE");
        assert_eq!(
            request.url,
            "https://research.example/alternate/api/v1/entities/objects/record%2F%C3%BC"
        );
        assert_eq!(request.headers["if-match"], "\"observed:7\"");
        assert_eq!(request.headers["idempotency-key"], "same-delete-intent");
        assert!(request.body.is_none());
    }
}
