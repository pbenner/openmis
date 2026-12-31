use super::*;
fn error_status(code: Option<&str>) -> u16 {
    match code {
        Some("invalid_request") => 400,
        Some("forbidden" | "protected") => 403,
        Some("not_found" | "process_context_unavailable") => 404,
        Some("precondition_failed") => 412,
        Some("temporarily_unavailable") => 503,
        Some(
            "unsupported_native_behavior"
            | "unsupported_process_context"
            | "invalid_process_context"
            | "process_context_incompatible"
            | "validation_failed",
        ) => 422,
        _ => 409,
    }
}
pub(super) fn public_operation(
    record: &PublicOperation,
    trace: &TraceId,
) -> Result<dto::Operation, Failure> {
    match record {
        PublicOperation::Native(record) => operation(record, trace),
        PublicOperation::Queued(record) => queued(record, trace),
    }
}
fn queued(record: &QueuedReceipt, trace: &TraceId) -> Result<dto::Operation, Failure> {
    let timestamp = |seconds| {
        chrono::DateTime::from_timestamp(seconds, 0)
            .map(|t| dto::Timestamp(t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)))
            .ok_or(Failure::Unavailable)
    };
    let terminal = record.job.state == openmis_coordination::jobs::JobState::Rejected;
    Ok(dto::Operation {
        id: dto::Id(record.job.id.clone()),
        revision: dto::Revision(record.revision()),
        operation_id: record.job.kind.clone(),
        state: serde_json::from_value(serde_json::json!(record.state()))
            .map_err(|_| Failure::Unavailable)?,
        accepted_at: timestamp(record.accepted_at)?,
        updated_at: timestamp(record.updated_at)?,
        progress: Presence::Missing,
        result: Presence::Missing,
        error: if terminal {
            Presence::Present(dto::Problem {
                r#type: "about:blank".into(),
                title: "Request stopped before native admission".into(),
                status: error_status(record.job.error_code.as_deref()).into(),
                detail: "The queued request ended without starting a native mutation.".into(),
                code: record.job.error_code.clone().ok_or(Failure::Unavailable)?,
                trace_id: trace.0.clone(),
                field_errors: vec![],
                operation_id: Presence::Present(dto::Id(record.job.id.clone())),
                current_revision: Presence::Missing,
                retryable: Presence::Present(false),
            })
        } else {
            Presence::Missing
        },
        cancellable: !terminal,
        result_pruned: Presence::Missing,
        result_identity: Presence::Missing,
    })
}
pub(super) fn operation(
    record: &OperationRecord,
    trace: &TraceId,
) -> Result<dto::Operation, Failure> {
    let timestamp = |seconds| {
        chrono::DateTime::from_timestamp(seconds, 0)
            .map(|t| dto::Timestamp(t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)))
            .ok_or(Failure::Unavailable)
    };
    let terminal_error = matches!(
        record.state,
        OperationState::Failed | OperationState::Cancelled
    );
    let result = if record.state == OperationState::Completed && !record.result_pruned {
        Presence::Present(
            dto::OperationResult::from_json(
                record.result_body.as_deref().ok_or(Failure::Unavailable)?,
            )
            .map_err(|_| Failure::Unavailable)?,
        )
    } else {
        Presence::Missing
    };
    let identity = if record.result_pruned {
        Presence::Present(
            serde_json::from_value(record.result_identity.clone().ok_or(Failure::Unavailable)?)
                .map_err(|_| Failure::Unavailable)?,
        )
    } else {
        Presence::Missing
    };
    Ok(dto::Operation {
        id: dto::Id(record.id.clone()),
        revision: dto::Revision(record.revision.to_string()),
        operation_id: record.operation_id.clone(),
        state: serde_json::from_value(serde_json::json!(record.state))
            .map_err(|_| Failure::Unavailable)?,
        accepted_at: timestamp(record.accepted_at)?,
        updated_at: timestamp(record.updated_at)?,
        progress: Presence::Missing,
        result,
        error: if terminal_error {
            match &record.error_code {
                Some(code) => Presence::Present(dto::Problem {
                    r#type: "about:blank".into(),
                    title: "Operation stopped".into(),
                    status: error_status(Some(code)).into(),
                    detail: "The operation ended without publishing a change.".into(),
                    code: code.clone(),
                    trace_id: trace.0.clone(),
                    field_errors: if code == "validation_failed" {
                        record
                            .validation_fields
                            .iter()
                            .map(|f| dto::FieldError {
                                path: f.path.clone(),
                                code: f.code.clone(),
                                message: f.message.clone(),
                            })
                            .collect()
                    } else {
                        vec![]
                    },
                    operation_id: Presence::Present(dto::Id(record.id.clone())),
                    current_revision: Presence::Missing,
                    retryable: Presence::Present(false),
                }),
                None if record.state == OperationState::Cancelled => Presence::Missing,
                None => return Err(Failure::Unavailable),
            }
        } else {
            Presence::Missing
        },
        cancellable: record.decision.is_none()
            && !record.state.terminal()
            && !record.cancel_requested,
        result_pruned: if record.result_pruned {
            Presence::Present(true)
        } else {
            Presence::Missing
        },
        result_identity: identity,
    })
}
