use super::*;
use openmis_coordination::operation::RequestIdentity;
use serde_json::json;
fn request(
    operation: &str,
    target: &str,
    payload: serde_json::Value,
    revision: Option<&str>,
) -> OperationRequest {
    OperationRequest {
        principal: "actor".into(),
        idempotency_key: "typed-native-command".into(),
        identity: RequestIdentity {
            operation_id: operation.into(),
            target: target.into(),
            payload,
            preconditions: revision
                .map(|v| BTreeMap::from([("if-match".into(), format!("\"{v}\""))]))
                .unwrap_or_default(),
        },
    }
}
#[test]
fn native_commands_preserve_targets_omission_and_conditional_identity() {
    let create = request(
        "create_entity",
        "records:projects",
        json!({"code":"P","description":null,"placement":{"kind":"space","parent_id":"S"}}),
        None,
    );
    assert!(
        matches!(decode(&create,None,None,None).unwrap(),Command::Organization(OrganizationCommand::CreateProject{space,description:None,..}) if space=="S")
    );
    let invalid = request(
        "create_entity",
        "records:spaces",
        json!({"code":"S","metadata":"{}"}),
        None,
    );
    assert!(matches!(
        decode(&invalid, None, None, None),
        Err(MutationError::Unsupported)
    ));
    let delete = request(
        "delete_entity",
        "record:objects:3:obj",
        json!({}),
        Some("opaque-revision"),
    );
    assert!(
        matches!(decode(&delete,None,None,None).unwrap(),Command::Lifecycle(LifecycleCommand::Delete{expected_revision,reason,..}) if expected_revision=="opaque-revision" && reason.as_str().is_empty())
    );
    let wrong = request(
        "delete_entity",
        "record:objects:2:obj",
        json!({}),
        Some("revision"),
    );
    assert!(matches!(
        decode(&wrong, None, None, None),
        Err(MutationError::Invalid)
    ));
    let restore = request(
        "restore_entity",
        "record:objects:3:obj",
        json!({"placement":{"kind":"shared"}}),
        Some("revision"),
    );
    assert!(matches!(
        decode(&restore, None, None, None),
        Err(MutationError::Unsupported)
    ));
    let missing = request("delete_entity", "record:objects:3:obj", json!({}), None);
    assert!(matches!(
        decode(&missing, None, None, None),
        Err(MutationError::Precondition)
    ));
    let relation = request(
        "create_relation",
        "relations",
        json!({"kind":"parent_child","source":{"kind":"objects","id":"parent"},"target":{"kind":"objects","id":"child"}}),
        None,
    );
    assert!(
        matches!(decode(&relation,None,None,None).unwrap(),Command::Relation(RelationCommand::Create(RelationInput{source,target,..})) if source.id=="parent" && target.id=="child")
    );
}

#[test]
fn unassembled_guidance_cannot_be_silently_discarded_by_a_native_worker() {
    let body = json!({"code":"S", "process_context": {
        "process_id":"process:fixture", "process_revision":"process:fixture:1",
        "node_id":"measure", "binding_role":"output",
        "binding":{"schema_release_id":"catalog:quality:1","kind":"objects","type_code":"QUALITY_SPECIMEN"}
    }});
    for (operation, target) in [
        ("create_entity", "records:spaces"),
        ("update_entity", "record:objects:3:obj"),
    ] {
        let input = request(operation, target, body.clone(), Some("revision"));
        assert!(matches!(
            decode(&input, None, None, None),
            Err(MutationError::Unsupported)
        ));
    }
}
