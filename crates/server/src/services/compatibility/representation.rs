use super::*;
use openmis_coordination::{handover::HandoverState, management::ManagementResult};
use serde_json::json;

pub(super) fn handover(effect: ManagementEffect) -> Result<dto::Handover, ManagementError> {
    let ManagementEffect::Handover {
        record,
        updated_at,
        advance_requested,
    } = effect
    else {
        return Err(ManagementError::Invalid);
    };
    let required = [
        "drain",
        "worker_isolation",
        "worker_retirement",
        "database_fencing",
        "settlement",
        "compatibility_assessment",
        "ownership_activation",
    ];
    let mut completed = vec![];
    for (field, label) in [
        ("isolated_workers", "worker_isolation"),
        ("retired_workers", "worker_retirement"),
        ("database_fences", "database_fencing"),
        ("settled", "settlement"),
        ("assessment", "compatibility_assessment"),
    ] {
        let present = match field {
            "database_fences" => record.verified_checks[field]
                .as_object()
                .is_some_and(|v| v.len() == 3),
            "settled" => record.verified_checks[field] == true,
            "assessment" => record.verified_checks[field]["state"] == "compatible",
            _ => record.verified_checks[field]
                .as_array()
                .is_some_and(|v| !v.is_empty()),
        };
        if present {
            completed.push(label);
        }
    }
    // The local controller enrolls its inventory only after existing work drains.
    if record.verified_checks.get("runtime").is_some() {
        completed.push("drain");
    }
    let terminal = matches!(
        record.state,
        HandoverState::OpenmisActive | HandoverState::LegacyActive
    );
    if terminal {
        completed.push("ownership_activation");
    }
    let mut blockers = record.blocking_reasons;
    if let Some(id) = record.superseded_by {
        blockers.push(format!("Superseded by handover {id}."));
    } else if !terminal {
        blockers.push(if advance_requested {"Advancement requested; the local operator must verify retirement, settlement and compatibility before activation."}else{"A local operator must verify physical writer retirement, settlement and compatibility before activation."}.into());
    }
    dto::Handover::from_json(&json!({"id":record.id,"revision":format!("handover:{}",record.revision),"target_family":record.target_family,"epoch":record.new_epoch.unwrap_or(record.old_epoch).to_string(),"state":record.state,"required_checks":required,"completed_checks":completed,"blocking_reasons":blockers,"updated_at":updated_at}).to_string()).map_err(|_|ManagementError::Unavailable)
}
pub(super) fn result(effect: ManagementEffect) -> Result<ManagementResult, ManagementError> {
    let (kind, value) = match effect {
        ManagementEffect::Assessment(value) => {
            dto::CompatibilityReport::from_json(&value.to_string())
                .map_err(|_| ManagementError::Invalid)?;
            ("compatibility_report", value)
        }
        other => (
            "handover",
            serde_json::to_value(handover(other)?).map_err(|_| ManagementError::Unavailable)?,
        ),
    };
    let identity = json!({"kind":kind,"id":value["id"],"revision":value["revision"]});
    let result = dto::OperationResult::from_json(&json!({"kind":kind,"value":value}).to_string())
        .map_err(|_| ManagementError::Unavailable)?;
    Ok(ManagementResult {
        body: result.to_json().map_err(|_| ManagementError::Unavailable)?,
        identity,
    })
}
