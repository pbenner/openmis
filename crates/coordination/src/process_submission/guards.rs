use super::*;
use openmis_domain::process::{ProcessDefinition, ProcessState, TypeKind};

pub(super) async fn requested(
    c: &mut PgConnection,
    op: &OperationRecord,
) -> Result<Option<SubmissionContext>, ManagementError> {
    if op.operation_id == "finalize_transfer" {
        return transfer_context(c, op).await;
    }
    if !matches!(op.operation_id.as_str(), "create_entity" | "update_entity") {
        return Ok(None);
    }
    let request: Value =
        serde_json::from_str(op.request_body.as_deref().ok_or(ManagementError::Invalid)?)
            .map_err(|_| ManagementError::Invalid)?;
    request
        .get("payload")
        .and_then(|p| p.get("process_context"))
        .map(|v| serde_json::from_value(v.clone()).map_err(|_| ManagementError::Invalid))
        .transpose()
}
pub(super) async fn request(
    c: &mut PgConnection,
    op: &OperationRecord,
    intent: &SubmissionIntent,
) -> Result<(), ManagementError> {
    if requested(c, op).await?.as_ref() != Some(&intent.context) {
        return Err(ManagementError::Invalid);
    }
    let kind = match intent.context.binding.kind {
        TypeKind::Objects => "objects",
        TypeKind::Collections => "collections",
        TypeKind::Datasets => "datasets",
    };
    let target = if op.operation_id == "finalize_transfer" {
        // transfer_context checked the exact bound transfer and dataset type.
        op.target.clone()
    } else if op.operation_id == "create_entity" {
        format!("records:{kind}")
    } else {
        format!(
            "record:{kind}:{}:{}",
            intent.entity_id.len(),
            intent.entity_id
        )
    };
    if kind != intent.entity_kind
        || target != op.target
        || intent.entity_id.is_empty()
        || intent.entity_id.len() > 512
        || intent.entity_revision.is_empty()
        || intent.entity_revision.len() > 256
    {
        return Err(ManagementError::Invalid);
    }
    Ok(())
}
pub(super) fn result(
    op: &OperationRecord,
    intent: &SubmissionIntent,
    body: Option<&str>,
    identity: Option<&Value>,
) -> Result<(), ManagementError> {
    let body: Value = serde_json::from_str(body.ok_or(ManagementError::Invalid)?)
        .map_err(|_| ManagementError::Invalid)?;
    let identity = identity.ok_or(ManagementError::Invalid)?;
    if op.operation_id == "finalize_transfer" {
        // Native record verification belongs to the retained publication intent.
        // The public transfer receipt identifies its single resulting dataset.
        return if body["kind"] == "transfer"
            && intent.entity_kind == "datasets"
            && body["value"]["published_resources"]
                == serde_json::json!([{"kind":"dataset","id":intent.entity_id}])
            && identity["kind"] == "transfer"
            && identity["id"] == body["value"]["id"]
            && identity["id"].as_str() == op.target.strip_prefix("transfer:")
        {
            Ok(())
        } else {
            Err(ManagementError::Invalid)
        };
    }
    if body["kind"] != "entity"
        || body["value"]["kind"] != intent.entity_kind
        || body["value"]["id"] != intent.entity_id
        || body["value"]["revision"] != intent.entity_revision
        || body["value"]["type_code"] != intent.context.binding.type_code
        || identity["kind"] != "entity"
        || identity["id"] != intent.entity_id
        || identity["revision"] != intent.entity_revision
    {
        return Err(ManagementError::Invalid);
    }
    Ok(())
}

async fn transfer_context(
    c: &mut PgConnection,
    op: &OperationRecord,
) -> Result<Option<SubmissionContext>, ManagementError> {
    // Never take workflow context from the finalization payload: the transfer
    // manifest fixes it before any bytes arrive. Bind by operation, principal,
    // installation and target, not a caller-supplied transfer identifier alone.
    let identity: Option<Value> = sqlx::query_scalar(
        "SELECT identity FROM openmis_control.transfer WHERE operation_id=$1 AND principal=$2 AND installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) AND 'transfer:'||id=$3",
    )
    .bind(&op.id)
    .bind(&op.principal)
    .bind(&op.target)
    .fetch_optional(c)
    .await
    .map_err(unavailable)?;
    let Some(target) = identity.as_ref().and_then(|v| v.get("target")) else {
        return Ok(None);
    };
    let Some(value) = target.get("process_context") else {
        return Ok(None);
    };
    let context: SubmissionContext =
        serde_json::from_value(value.clone()).map_err(|_| ManagementError::Invalid)?;
    if target["kind"] != "dataset_registration"
        || context.binding.kind != TypeKind::Datasets
        || target["type_code"] != context.binding.type_code
    {
        return Err(ManagementError::Invalid);
    }
    Ok(Some(context))
}
pub(super) async fn process(
    c: &mut PgConnection,
    intent: &SubmissionIntent,
) -> Result<(), ManagementError> {
    let context = &intent.context;
    // The head lock serializes workspace/access observations with workflow edits
    // through the control commit decision; historical revisions remain immutable.
    let head: Option<i64>=sqlx::query_scalar("SELECT head FROM openmis_control.process WHERE installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) AND id=$1 FOR SHARE NOWAIT").bind(&context.process_id).fetch_optional(&mut *c).await.map_err(unavailable)?;
    let head = head.ok_or(ManagementError::NotFound)?;
    if format!("process:{}:{head}", context.process_id) != intent.observed_head_revision {
        return Err(ManagementError::Precondition);
    }
    let number = crate::processes::revision_number(&context.process_id, &context.process_revision)?;
    let document: Option<Value>=sqlx::query_scalar("SELECT document FROM openmis_control.process_revision WHERE installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) AND process_id=$1 AND number=$2").bind(&context.process_id).bind(number).fetch_optional(&mut *c).await.map_err(unavailable)?;
    let process: ProcessDefinition =
        serde_json::from_value(document.ok_or(ManagementError::NotFound)?)
            .map_err(|_| ManagementError::Unavailable)?;
    if process.state != ProcessState::Published
        || process.published_revision.as_deref() != Some(context.process_revision.as_str())
        || process.revision != context.process_revision
        || process.id != context.process_id
        || !process.draft.proposal_ids.is_empty()
    {
        return Err(ManagementError::Invalid);
    }
    let node = process
        .draft
        .steps
        .iter()
        .find(|n| n.id == context.node_id)
        .ok_or(ManagementError::NotFound)?;
    let bindings = match context.binding_role {
        BindingRole::Input => &node.inputs,
        BindingRole::Output => &node.outputs,
    };
    if bindings.iter().filter(|b| **b == context.binding).count() != 1 {
        return Err(ManagementError::Invalid);
    }
    if !process
        .draft
        .schema_release_ids
        .contains(&context.binding.schema_release_id)
    {
        return Err(ManagementError::Invalid);
    }
    // Published process and catalog rows are immutable and were validated on
    // publication. Check retained identities without parsing entire bundles
    // while prepared native transactions await the short control decision.
    let retained:i64=sqlx::query_scalar("SELECT count(*) FROM openmis_control.catalog_release WHERE installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) AND id=ANY($1)")
        .bind(&process.draft.schema_release_ids).fetch_one(c).await.map_err(unavailable)?;
    if retained != process.draft.schema_release_ids.len() as i64 {
        return Err(ManagementError::Invalid);
    }
    Ok(())
}
