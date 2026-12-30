use super::*;
pub(super) fn requested(op: &OperationRecord) -> bool {
    matches!(
        op.operation_id.as_str(),
        "update_entity_file" | "create_snapshot" | "delete_snapshot"
    )
}
fn payload(op: &OperationRecord) -> Result<Value, ManagementError> {
    let request: Value =
        serde_json::from_str(op.request_body.as_deref().ok_or(ManagementError::Invalid)?)
            .map_err(|_| ManagementError::Invalid)?;
    request
        .get("payload")
        .filter(|p| p.is_object())
        .cloned()
        .ok_or(ManagementError::Invalid)
}
pub(super) fn request(
    op: &OperationRecord,
    intent: &ExtensionIntent,
) -> Result<(), ManagementError> {
    if !requested(op)
        || op.target != intent.effect.target()
        || !op.targets.contains(&intent.effect.target())
        || !op
            .publication_scopes
            .contains(&intent.effect.owner().scope())
    {
        return Err(ManagementError::Invalid);
    }
    let document = payload(op)?;
    let payload = document.as_object().ok_or(ManagementError::Invalid)?;
    match &intent.effect {
        ExtensionEffect::Annotation(a) => {
            if op.operation_id != "update_entity_file"
                || payload.is_empty()
                || payload
                    .keys()
                    .any(|k| !matches!(k.as_str(), "description" | "metadata"))
            {
                return Err(ManagementError::Invalid);
            }
            if payload
                .get("description")
                .is_some_and(|v| v.as_str() != Some(&a.content.description))
            {
                return Err(ManagementError::Invalid);
            }
            if let Some(value) = payload.get("metadata") {
                let metadata: Value =
                    serde_json::from_str(value.as_str().ok_or(ManagementError::Invalid)?)
                        .map_err(|_| ManagementError::Invalid)?;
                if metadata != a.content.metadata {
                    return Err(ManagementError::Invalid);
                }
            }
        }
        ExtensionEffect::Snapshot(s) => {
            if op.operation_id != "create_snapshot"
                || payload.len() != 1
                || payload.get("label").and_then(Value::as_str) != Some(&s.label)
                || !op.allocated_ids.contains(&s.id)
            {
                return Err(ManagementError::Invalid);
            }
        }
        ExtensionEffect::DeleteSnapshot(s) => {
            let request: Value =
                serde_json::from_str(op.request_body.as_deref().ok_or(ManagementError::Invalid)?)
                    .map_err(|_| ManagementError::Invalid)?;
            let expected = serde_json::json!({intent.effect.target():s.expected_revision});
            if op.operation_id != "delete_snapshot"
                || !payload.is_empty()
                || request["preconditions"] != expected
            {
                return Err(ManagementError::Invalid);
            }
        }
    }
    Ok(())
}
pub(super) fn result(
    intent: &ExtensionIntent,
    body: Option<&str>,
    identity: Option<&Value>,
) -> Result<(), ManagementError> {
    let saved: Value =
        serde_json::from_str(&intent.result_body).map_err(|_| ManagementError::Invalid)?;
    let actual: Value = serde_json::from_str(body.ok_or(ManagementError::Invalid)?)
        .map_err(|_| ManagementError::Invalid)?;
    if let ExtensionEffect::DeleteSnapshot(s) = &intent.effect {
        let expected = serde_json::json!({"kind":"deletion","value":{"target_type":"snapshot","target_id":s.id,"purged":false}});
        let expected_identity = serde_json::json!({"kind":"deletion","id":s.id});
        return if actual == expected
            && saved == expected
            && identity == Some(&expected_identity)
            && intent.result_identity == expected_identity
        {
            Ok(())
        } else {
            Err(ManagementError::Invalid)
        };
    }
    let kind = match intent.effect {
        ExtensionEffect::Annotation(_) => "entity_file",
        ExtensionEffect::Snapshot(_) => "snapshot",
        ExtensionEffect::DeleteSnapshot(_) => "deletion",
    };
    let owner =
        serde_json::to_value(intent.effect.owner()).map_err(|_| ManagementError::Invalid)?;
    if actual != saved
        || identity != Some(&intent.result_identity)
        || saved["kind"] != kind
        || saved["value"]["id"] != intent.effect.id()
        || saved["value"]["owner"] != owner
        || intent.result_identity["kind"] != kind
        || intent.result_identity["id"] != intent.effect.id()
    {
        return Err(ManagementError::Invalid);
    }
    if let ExtensionEffect::Snapshot(s) = &intent.effect {
        let value = saved["value"].as_object().ok_or(ManagementError::Invalid)?;
        if value.keys().any(|k| {
            !matches!(
                k.as_str(),
                "id" | "revision" | "owner" | "label" | "created" | "file_count"
            )
        }) || value.get("label").and_then(Value::as_str) != Some(&s.label)
            || value.get("file_count").and_then(Value::as_str)
                != Some(s.entries.len().to_string().as_str())
        {
            return Err(ManagementError::Invalid);
        }
    }
    Ok(())
}
pub(super) async fn current(
    c: &mut PgConnection,
    intent: &ExtensionIntent,
) -> Result<(), ManagementError> {
    match &intent.effect {
        ExtensionEffect::Annotation(a) => {
            let current = annotation_in(c, &a.owner, &a.file_id).await?;
            if current.as_ref().map(|a| &a.revision) != a.previous_revision.as_ref() {
                return Err(ManagementError::Precondition);
            }
        }
        ExtensionEffect::Snapshot(s) => {
            let exists:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM openmis_control.file_snapshot WHERE installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) AND id=$1)").bind(&s.id).fetch_one(c).await.map_err(unavailable)?;
            if exists {
                return Err(ManagementError::Conflict);
            }
        }
        ExtensionEffect::DeleteSnapshot(s) => {
            let actual: Option<(String, String, String)> = sqlx::query_as("SELECT owner_kind,owner_id,operation_id FROM openmis_control.file_snapshot s WHERE s.installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) AND s.id=$1 AND NOT EXISTS(SELECT 1 FROM openmis_control.file_snapshot_deletion d WHERE d.installation_id=s.installation_id AND d.snapshot_id=s.id)").bind(&s.id).fetch_optional(c).await.map_err(unavailable)?;
            if actual
                != Some((
                    s.owner.kind.clone(),
                    s.owner.id.clone(),
                    s.expected_revision.clone(),
                ))
            {
                return Err(ManagementError::Precondition);
            }
        }
    }
    Ok(())
}
pub(crate) async fn check_commit_in(
    c: &mut PgConnection,
    op: &OperationRecord,
    body: Option<&str>,
    identity: Option<&Value>,
) -> Result<(), ManagementError> {
    let intent = intent_in(c, &op.id).await?;
    match (requested(op), intent) {
        (false, None) => Ok(()),
        (true, Some(intent)) => {
            request(op, &intent)?;
            result(&intent, body, identity)?;
            current(c, &intent).await?;
            if let ExtensionEffect::Annotation(a) = &intent.effect {
                let current = annotation_in(c, &a.owner, &a.file_id).await?;
                let old = current.map(|a| a.content).unwrap_or(AnnotationContent {
                    description: String::new(),
                    metadata: serde_json::json!({}),
                });
                let payload = payload(op)?;
                if (payload.get("description").is_none()
                    && a.content.description != old.description)
                    || (payload.get("metadata").is_none() && a.content.metadata != old.metadata)
                {
                    return Err(ManagementError::Invalid);
                }
            }
            Ok(())
        }
        _ => Err(ManagementError::Invalid),
    }
}
