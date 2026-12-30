//! Extension attribution is assigned by the control decision, never fabricated
//! from native file timestamps. The immutable intent retains the receipt template;
//! the decision seals its exact completed timestamp and resource revision.
use super::*;

impl ExtensionIntent {
    pub fn delete_snapshot(snapshot: &FileSnapshot) -> Result<Self, ManagementError> {
        let effect = ExtensionEffect::DeleteSnapshot(SnapshotDeletion {
            id: snapshot.manifest.id.clone(),
            owner: snapshot.manifest.owner.clone(),
            expected_revision: snapshot.revision.clone(),
        });
        effect.validate()?;
        Ok(Self {
            result_body: serde_json::json!({"kind":"deletion","value":{"target_type":"snapshot","target_id":effect.id(),"purged":false}}).to_string(),
            result_identity: serde_json::json!({"kind":"deletion","id":effect.id()}), effect,
        })
    }
    pub fn snapshot(
        manifest: SnapshotManifest,
        operation: &str,
        actor: &str,
    ) -> Result<Self, ManagementError> {
        manifest.validate()?;
        types::identity(operation)?;
        types::identity(actor)?;
        Ok(Self {
            result_body: serde_json::json!({"kind":"snapshot","value":{
                "id":manifest.id,"revision":operation,"owner":manifest.owner,
                "label":manifest.label,"file_count":manifest.entries.len().to_string(),
                "created":{"actor_id":actor,"at":null}
            }})
            .to_string(),
            result_identity: serde_json::json!({"kind":"snapshot","id":manifest.id}),
            effect: ExtensionEffect::Snapshot(manifest),
        })
    }
}
pub(super) fn render(
    intent: &ExtensionIntent,
    op: &OperationRecord,
    at: Option<&str>,
) -> Result<Option<String>, ManagementError> {
    let field = match &intent.effect {
        ExtensionEffect::Snapshot(_) => "created",
        ExtensionEffect::Annotation(_) => "annotation_modified",
        ExtensionEffect::DeleteSnapshot(_) => return Ok(None),
    };
    let mut body: Value =
        serde_json::from_str(&intent.result_body).map_err(|_| ManagementError::Invalid)?;
    // Older component-only receipts without attribution stay readable. Public
    // receipts supply a controlled attribution template before the decision.
    if body["value"].get(field).is_none() {
        return Ok(None);
    }
    let created = &body["value"][field];
    if (matches!(intent.effect, ExtensionEffect::Snapshot(_)) && body["value"]["revision"] != op.id)
        || created.as_object().is_none_or(|v| v.len() != 2)
        || created["actor_id"] != op.principal
        || created.get("at") != Some(&Value::Null)
    {
        return Err(ManagementError::Invalid);
    }
    if let ExtensionEffect::Annotation(update) = &intent.effect {
        let metadata: Value = serde_json::from_str(
            body["value"]["metadata"]
                .as_str()
                .ok_or(ManagementError::Invalid)?,
        )
        .map_err(|_| ManagementError::Invalid)?;
        if body["value"]["description"] != update.content.description
            || metadata != update.content.metadata
        {
            return Err(ManagementError::Invalid);
        }
    }
    if let Some(at) = at {
        body["value"][field]["at"] = Value::String(at.into());
    }
    Ok(Some(body.to_string()))
}
pub(crate) async fn complete_in(
    c: &mut PgConnection,
    op: &OperationRecord,
    body: Option<&str>,
    at: &str,
) -> Result<Option<String>, ManagementError> {
    if !matches!(
        op.operation_id.as_str(),
        "create_snapshot" | "update_entity_file"
    ) {
        return Ok(None);
    }
    let intent = intent_in(c, &op.id)
        .await?
        .ok_or(ManagementError::Invalid)?;
    let Some(completed) = render(&intent, op, Some(at))? else {
        return Ok(None);
    };
    let actual: Value = serde_json::from_str(body.ok_or(ManagementError::Invalid)?)
        .map_err(|_| ManagementError::Invalid)?;
    let original: Value =
        serde_json::from_str(&intent.result_body).map_err(|_| ManagementError::Invalid)?;
    let canonical: Value =
        serde_json::from_str(&completed).map_err(|_| ManagementError::Invalid)?;
    if actual != original && actual != canonical {
        return Err(ManagementError::Invalid);
    }
    Ok(Some(completed))
}
