use openmis_contracts::{Wire, dto};
use openmis_coordination::management::{ManagementError, ManagementResult};
use openmis_domain::process::ProcessDefinition;
use serde_json::json;

pub(crate) fn definition(
    record: &ProcessDefinition,
) -> Result<dto::ProcessDefinition, ManagementError> {
    let mut value =
        serde_json::to_value(&record.draft).map_err(|_| ManagementError::Unavailable)?;
    let updated = chrono::DateTime::from_timestamp_micros(record.updated_at_unix_micros)
        .ok_or(ManagementError::Unavailable)?
        .to_rfc3339_opts(chrono::SecondsFormat::Micros, true);
    let fields = json!({"id":record.id,"revision":record.revision,"state":record.state,"published_revision":record.published_revision,"author_id":record.author_id,"updated_at":updated});
    value
        .as_object_mut()
        .ok_or(ManagementError::Unavailable)?
        .extend(
            fields
                .as_object()
                .ok_or(ManagementError::Unavailable)?
                .clone(),
        );
    dto::ProcessDefinition::from_json(&value.to_string()).map_err(|_| ManagementError::Unavailable)
}
pub(super) fn result(record: &ProcessDefinition) -> Result<ManagementResult, ManagementError> {
    let definition = definition(record)?;
    let result =
        dto::OperationResult::from_json(&json!({"kind":"process","value":definition}).to_string())
            .map_err(|_| ManagementError::Unavailable)?;
    Ok(ManagementResult {
        body: result.to_json().map_err(|_| ManagementError::Unavailable)?,
        identity: json!({"kind":"process","id":record.id,"revision":record.revision}),
    })
}
