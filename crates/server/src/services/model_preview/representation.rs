use openmis_contracts::{Wire, dto};
use openmis_coordination::management::{ManagementError, ManagementResult};
use openmis_domain::metadata::{
    preview::{ChangeKind, DefinitionKey},
    preview_record::ModelPreview,
};
use serde_json::json;
fn path(key: &DefinitionKey) -> String {
    // JSON Pointer tokens preserve punctuation without ambiguous concatenation.
    let escape = |s: &str| s.replace('~', "~0").replace('/', "~1");
    format!(
        "/definitions/{}/{}/{}",
        serde_json::to_value(key.kind)
            .unwrap_or_default()
            .as_str()
            .unwrap_or("unknown"),
        escape(key.owner.as_deref().unwrap_or("")),
        escape(&key.code)
    )
}
pub(super) fn preview(record: &ModelPreview) -> Result<dto::ModelPreview, ManagementError> {
    let a = &record.input.assessment;
    let blocked: std::collections::BTreeSet<_> = a.blockers.iter().map(|b| &b.key).collect();
    let changes:Vec<_>=a.changes.iter().map(|c|json!({"kind":match c.kind {ChangeKind::Addition=>"addition",ChangeKind::Equivalent=>"equivalent",ChangeKind::Update|ChangeKind::Removal=>"update"},"definition_path":path(&c.key),"description":match c.kind {ChangeKind::Addition=>"Add native definition.",ChangeKind::Equivalent=>"Native definition is unchanged.",ChangeKind::Update=>"Update native definition.",ChangeKind::Removal=>"Remove previously activated native definition."},"affected_record_count":c.affected_records.to_string(),"blocking":blocked.contains(&c.key)})).collect();
    let blockers:Vec<_>=a.blockers.iter().map(|b|json!({"path":path(&b.key),"code":serde_json::to_value(b.code).unwrap_or_default(),"message":b.message})).collect();
    let expiry = chrono::DateTime::from_timestamp_micros(record.input.expires_at_unix_micros)
        .ok_or(ManagementError::Unavailable)?
        .to_rfc3339_opts(chrono::SecondsFormat::Micros, true);
    dto::ModelPreview::from_json(&json!({"id":record.id,"revision":record.revision,"bundle_revision":record.input.bundle_revision,"current_model_revision":a.native_revision,"expires_at":expiry,"changes":changes,"blockers":blockers,"can_apply":a.can_apply(),"source":record.input.source}).to_string()).map_err(|_|ManagementError::Unavailable)
}
pub(super) fn result(record: &ModelPreview) -> Result<ManagementResult, ManagementError> {
    let value = preview(record)?;
    let result =
        dto::OperationResult::from_json(&json!({"kind":"model_preview","value":value}).to_string())
            .map_err(|_| ManagementError::Unavailable)?;
    Ok(ManagementResult {
        body: result.to_json().map_err(|_| ManagementError::Unavailable)?,
        identity: json!({"kind":"model_preview","id":record.id,"revision":record.revision}),
    })
}
