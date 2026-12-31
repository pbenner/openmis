use super::*;
use crate::http::operations::{OperationVisibility, VisibilityError};
use openmis_coordination::{jobs::QueuedReceipt, operation::OperationRecord};
use openmis_domain::authorization::{AccessContext, Action, authorize_definition};
use std::{future::Future, pin::Pin};

enum TargetCheck {
    QueuedStatus,
    Detail,
}

impl RecordServices {
    pub async fn visible_targets(
        &self,
        context: &AccessContext,
        now: i64,
        targets: &[String],
    ) -> Result<bool, ReadError> {
        self.check_targets(context, now, targets, TargetCheck::Detail)
            .await
    }
    async fn check_targets(
        &self,
        context: &AccessContext,
        now: i64,
        targets: &[String],
        check: TargetCheck,
    ) -> Result<bool, ReadError> {
        if targets.is_empty()
            || targets.len() > 256
            || authorize_definition(context, Action::Read, false, now).is_err()
        {
            return Ok(false);
        }
        for target in targets {
            if target == "native:definitions" {
                continue;
            }
            if let Some(id) = target.strip_prefix("relation:") {
                match self.relations.detail(&context.identity.id, now, id).await {
                    Ok(_) => continue,
                    Err(ReadError::NotFound | ReadError::Invalid) => return Ok(false),
                    Err(e) => return Err(e),
                }
            }
            let mut pieces = target.splitn(4, ':');
            if pieces.next() != Some("record") {
                return Ok(false);
            }
            let kind = match pieces.next() {
                Some("spaces") => RecordKind::Spaces,
                Some("projects") => RecordKind::Projects,
                Some("collections") => RecordKind::Collections,
                Some("objects") => RecordKind::Objects,
                Some("datasets") => RecordKind::Datasets,
                _ => return Ok(false),
            };
            let length = pieces.next();
            let Some(id) = pieces.next() else {
                return Ok(false);
            };
            if length != Some(id.len().to_string().as_str()) {
                return Ok(false);
            }
            let actor = &context.identity.id;
            let result = match check {
                TargetCheck::QueuedStatus => {
                    self.records.check_visibility(actor, now, kind, id).await
                }
                TargetCheck::Detail => self.records.detail(actor, now, kind, id).await.map(drop),
            };
            match result {
                Ok(_) => {}
                Err(ReadError::NotFound) => return Ok(false),
                Err(e) => return Err(e),
            }
        }
        Ok(true)
    }
}
fn known(operation: &str) -> bool {
    openmis_coordination::file_mutations::OPERATIONS.contains(&operation)
        || matches!(
            operation,
            "create_entity"
                | "update_entity"
                | "delete_entity"
                | "restore_entity"
                | "change_entity_lifecycle"
                | "create_relation"
                | "delete_relation"
        )
}
impl OperationVisibility for RecordServices {
    fn visible<'a>(
        &'a self,
        context: &'a AccessContext,
        operation: &'a OperationRecord,
        now: i64,
    ) -> Pin<Box<dyn Future<Output = Result<bool, VisibilityError>> + Send + 'a>> {
        Box::pin(async move {
            if !known(&operation.operation_id) {
                return Ok(false);
            };
            if let Some(evidence) = &operation.receipt_authorization {
                let authorized = self
                    .publication
                    .authorize_operation_status(&operation.id, operation.revision, || async {
                        let Some(current) = self
                            .access
                            .current(&context.identity.id)
                            .await
                            .map_err(|_| ReadError::Unavailable)?
                        else {
                            return Ok(false);
                        };
                        Ok(super::super::native::visibility::authorized(
                            evidence, &current, now,
                        ))
                    })
                    .await
                    .map_err(|_| VisibilityError)?;
                if !authorized {
                    return Ok(false);
                }
                // Pending/failed receipts contain no result payload. Permanent
                // deletion receipts retain validated scope because no row remains.
                if operation.state != openmis_coordination::operation::OperationState::Completed {
                    return Ok(true);
                }
                if openmis_coordination::file_mutations::OPERATIONS
                    .contains(&operation.operation_id.as_str())
                {
                    let Some(mut targets) =
                        super::super::native::visibility::retained_targets(evidence)
                    else {
                        return Ok(false);
                    };
                    let identity = operation.result_identity.as_ref();
                    let binding = if identity.is_some_and(|i| i["kind"] == "entity_file") {
                        let id = identity
                            .and_then(|i| i["id"].as_str())
                            .ok_or(VisibilityError)?;
                        self.control
                            .file_binding(id)
                            .await
                            .map_err(|_| VisibilityError)?
                    } else {
                        None
                    };
                    if let Some(binding) = &binding {
                        let kind = match binding.owner.kind.as_str() {
                            "objects" => RecordKind::Objects,
                            "collections" => RecordKind::Collections,
                            _ => return Ok(false),
                        };
                        targets.push(
                            openmis_compatibility::openbis_7_0::records::record_resource(
                                kind,
                                &binding.owner.id,
                            ),
                        );
                    }
                    targets.sort();
                    targets.dedup();
                    if !self
                        .visible_targets(context, now, &targets)
                        .await
                        .map_err(|_| VisibilityError)?
                    {
                        return Ok(false);
                    }
                    if let Some(binding) = &binding
                        && self
                            .control
                            .file_binding(&binding.id)
                            .await
                            .map_err(|_| VisibilityError)?
                            .as_ref()
                            != Some(binding)
                    {
                        return Err(VisibilityError);
                    }
                    return Ok(true);
                }
                if operation.operation_id == "delete_relation" {
                    let Some(targets) =
                        super::super::native::visibility::retained_targets(evidence)
                    else {
                        return Ok(false);
                    };
                    return self
                        .visible_targets(context, now, &targets)
                        .await
                        .map_err(|_| VisibilityError);
                }
                if operation.operation_id == "delete_entity"
                    && super::super::native::visibility::record_target(&operation.target)
                        .is_some_and(|(kind, _)| {
                            matches!(kind, RecordKind::Spaces | RecordKind::Projects)
                        })
                {
                    return Ok(true);
                }
            }
            self.visible_targets(context, now, &operation.targets)
                .await
                .map_err(|_| VisibilityError)
        })
    }
    fn queued_visible<'a>(
        &'a self,
        context: &'a AccessContext,
        request: &'a QueuedReceipt,
        now: i64,
    ) -> Pin<Box<dyn Future<Output = Result<bool, VisibilityError>> + Send + 'a>> {
        Box::pin(async move {
            if !known(&request.job.kind) {
                return Ok(false);
            };
            // A queued receipt exposes status only. Admission and completed
            // result visibility still require the full canonical detail path.
            self.check_targets(
                context,
                now,
                &request.visibility_targets,
                TargetCheck::QueuedStatus,
            )
            .await
            .map_err(|_| VisibilityError)
        })
    }
}
