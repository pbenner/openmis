//! Presentation meanings shared by browser and Linux UI; no ownership inference.
use crate::transport::UiError;
use openmis_contracts::{dto, values::Presence};
pub fn handover_label(state: &dto::HandoverState) -> &'static str {
    use dto::HandoverState::*;
    match state {
        LegacyActive => "openBIS active",
        DrainingLegacy => "Waiting for openBIS work to finish",
        LegacyFenced => "openBIS writer retired",
        OpenmisVerifying => "Verifying OpenMIS readiness",
        OpenmisActive => "OpenMIS active",
        DrainingOpenmis => "Waiting for OpenMIS work to finish",
        OpenmisFenced => "OpenMIS writer retired",
        LegacyVerifying => "Verifying openBIS readiness",
        Blocked => "Handover blocked",
    }
}
pub fn handover_terminal(state: &dto::HandoverState) -> bool {
    matches!(
        state,
        dto::HandoverState::LegacyActive | dto::HandoverState::OpenmisActive
    )
}
pub fn check_label(check: &str) -> &str {
    match check {
        "drain" => "Accepted work has finished",
        "worker_isolation" => "Outgoing workers are isolated",
        "worker_retirement" => "Outgoing workers are retired",
        "database_fencing" => "Outgoing database access is fenced",
        "settlement" => "Transactions, messages and file journals are settled",
        "compatibility_assessment" => "Fresh compatibility assessment passed",
        "ownership_activation" => "New application ownership is active",
        other => other,
    }
}
pub fn handover_guidance(state: &dto::HandoverState) -> &'static str {
    use dto::HandoverState::*;
    match state {
        LegacyActive | OpenmisActive => {
            "The controller recorded ownership activation. Only the local operator can issue fresh generation credentials and start the incoming application."
        }
        DrainingLegacy | DrainingOpenmis => {
            "New changes are closed. Let accepted work finish. An installation operator must then retire the outgoing workers and database access."
        }
        LegacyFenced | OpenmisFenced | OpenmisVerifying | LegacyVerifying => {
            "Keep both writer families stopped while the local controller verifies settlement and compatibility. A saved request or an operator note does not prove readiness."
        }
        Blocked => {
            "Keep writes closed. Resolve the recorded blockers with the installation operator. Aborting does not restore the previous writer; reversal requires a fresh verified transfer."
        }
    }
}
pub fn outcome_description(operation: &dto::Operation) -> &'static str {
    use dto::OperationState::*;
    match operation.state {
        Completed
            if matches!(
                operation.operation_id.as_str(),
                "create_handover" | "update_handover"
            ) =>
        {
            "The handover request was recorded. Follow the handover for verified checks and actual ownership activation."
        }
        Completed if operation.operation_id == "create_compatibility_assessment" => {
            "The assessment report was recorded. Its findings determine compatibility; completing an assessment does not enable writes."
        }
        Completed if operation.operation_id == "cancel_operation" => {
            "The cancellation request is recorded separately from the original operation’s outcome."
        }
        Completed if operation.operation_id == "create_transfer" => {
            "The staging transfer was created. Its files have not been published; inspect the transfer to upload or resume."
        }
        Completed if operation.operation_id == "cancel_transfer" => {
            "The cancellation outcome was recorded. Inspect the transfer for its actual state."
        }
        Completed => "All changes have been published.",
        Queued => {
            "The request is saved and waiting for validation. No native change has been admitted yet."
        }
        Failed => "The operation stopped without publishing the change.",
        Cancelled => "Cancellation and cleanup have been verified.",
        Recovering => "The server is recovering this operation. Do not repeat the original action.",
        CommitDecided | Committing => {
            "The commit decision is recorded. Cancellation can no longer stop this operation."
        }
        AbortDecided | Aborting => {
            "The operation is stopping. Cleanup must finish before the final outcome is published."
        }
        _ => "The request is accepted. Its final outcome has not yet been published.",
    }
}
pub fn handover_link(id: &str) -> String {
    format!(
        "/handovers/{}",
        percent_encoding::utf8_percent_encode(id, percent_encoding::NON_ALPHANUMERIC)
    )
}
pub fn operation_link(id: &str) -> String {
    format!(
        "/operations/{}",
        percent_encoding::utf8_percent_encode(id, percent_encoding::NON_ALPHANUMERIC)
    )
}
pub fn result_link(operation: &dto::Operation) -> Option<(String, &'static str)> {
    match &operation.result {
        Presence::Present(dto::OperationResult::Transfer { value }) => {
            Some((crate::transfers::link(&value.id.0), "Inspect file transfer"))
        }
        Presence::Present(dto::OperationResult::ModelPreview { value }) => Some((
            crate::models::preview_link(&value.id.0),
            "Inspect activation preview",
        )),
        Presence::Present(dto::OperationResult::ModelApplication { value }) => Some((
            crate::models::link(&value.model_id.0),
            "Inspect activated metadata model",
        )),
        Presence::Present(dto::OperationResult::SchemaProposal { value }) => Some((
            crate::proposals::link(&value.id.0, Some(&value.revision.0)),
            "View metadata proposal revision",
        )),
        Presence::Present(dto::OperationResult::Process { value }) => Some((
            crate::processes::link(&value.id.0, Some(&value.revision.0)),
            "View data model revision",
        )),
        Presence::Present(dto::OperationResult::Handover { value }) => {
            Some((handover_link(&value.id.0), "View handover"))
        }
        Presence::Present(dto::OperationResult::CompatibilityReport { .. }) => {
            Some(("/compatibility".into(), "View latest assessment"))
        }
        _ => match &operation.result_identity {
            Presence::Present(identity) if identity.kind == "transfer" => Some((
                crate::transfers::link(&identity.id.0),
                "Inspect file transfer",
            )),
            Presence::Present(identity) if identity.kind == "model_preview" => Some((
                crate::models::preview_link(&identity.id.0),
                "Inspect activation preview",
            )),
            Presence::Present(identity) if identity.kind == "model_application" => {
                Some(("/model-applications".into(), "Inspect application history"))
            }
            Presence::Present(identity) if identity.kind == "schema_proposal" => Some((
                crate::proposals::link(
                    &identity.id.0,
                    match &identity.revision {
                        Presence::Present(rev) => Some(&rev.0),
                        Presence::Missing => None,
                    },
                ),
                "View metadata proposal revision",
            )),
            Presence::Present(identity) if identity.kind == "process" => Some((
                crate::processes::link(
                    &identity.id.0,
                    match &identity.revision {
                        Presence::Present(rev) => Some(&rev.0),
                        Presence::Missing => None,
                    },
                ),
                "View data model revision",
            )),
            Presence::Present(identity) if identity.kind == "handover" => {
                Some((handover_link(&identity.id.0), "View handover"))
            }
            Presence::Present(identity) if identity.kind == "compatibility_report" => {
                Some(("/compatibility".into(), "View latest assessment"))
            }
            _ => None,
        },
    }
}
/// A transport failure can occur after durable acceptance. Keep the key and exact
/// intent for retry; known rejection permits refreshing a stale form.
pub fn uncertain(error: &UiError) -> bool {
    match error {
        UiError::Problem(p) => p.status.as_u64().is_none_or(|s| s >= 500),
        UiError::SessionExpired => false,
        _ => true,
    }
}
