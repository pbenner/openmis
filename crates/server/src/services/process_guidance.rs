//! Published workflow constraints at the native record commit boundary. Approved
//! catalog snapshots are immutable; using them never calls an external reviewer.
mod source;
mod validation;
use super::{commands, processes::representation};
use openmis_compatibility::openbis_7_0::{
    access::AccessDirectory,
    model_projection::SourceSemantics,
    mutations::workspace,
    records::{CanonicalRecord, RecordKind},
};
use openmis_contracts::{Wire, dto, process_context};
use openmis_coordination::{
    control::ControlStore,
    coordinator::CoordinatorError,
    operation::OperationRequest,
    process_submission::{SubmissionContext, SubmissionIntent},
};
use openmis_domain::{
    authorization::Resource,
    metadata::preview::TargetDefinition,
    process::{self, ProcessDefinition},
};
use sqlx::PgConnection;
use std::collections::BTreeMap;

#[derive(Clone)]
pub struct ProcessGuidance {
    control: ControlStore,
    repositories: BTreeMap<String, SourceSemantics>,
}
pub(crate) struct Observation {
    context: SubmissionContext,
    process: ProcessDefinition,
    head: ProcessDefinition,
    desired: Vec<TargetDefinition>,
    required: BTreeMap<String, bool>,
    scopes: Vec<Resource>,
}
fn business(code: &str) -> CoordinatorError {
    CoordinatorError::Business(code.into())
}
fn unavailable() -> CoordinatorError {
    business("process_context_unavailable")
}
fn incompatible() -> CoordinatorError {
    business("process_context_incompatible")
}
impl ProcessGuidance {
    pub fn new(
        control: ControlStore,
        repositories: BTreeMap<String, SourceSemantics>,
    ) -> Result<Self, CoordinatorError> {
        if repositories.is_empty()
            || repositories.len() > 256
            || repositories.keys().any(|r| r.is_empty() || r.len() > 2048)
        {
            return Err(CoordinatorError::Invalid);
        }
        Ok(Self {
            control,
            repositories,
        })
    }
    pub(crate) async fn observe(
        &self,
        request: &OperationRequest,
        kind: RecordKind,
        type_code: &str,
        c: &mut PgConnection,
        access: &AccessDirectory,
    ) -> Result<Option<Observation>, CoordinatorError> {
        self.observe_inner(request, kind, type_code, c, access, None)
            .await
    }
    pub(crate) async fn observe_staging(
        &self,
        request: &OperationRequest,
        kind: RecordKind,
        type_code: &str,
        c: &mut PgConnection,
        access: &AccessDirectory,
        now: i64,
    ) -> Result<Option<Observation>, CoordinatorError> {
        self.observe_inner(request, kind, type_code, c, access, Some(now))
            .await
    }
    async fn observe_inner(
        &self,
        request: &OperationRequest,
        kind: RecordKind,
        type_code: &str,
        c: &mut PgConnection,
        access: &AccessDirectory,
        staging: Option<i64>,
    ) -> Result<Option<Observation>, CoordinatorError> {
        let value = match request.identity.operation_id.as_str() {
            "create_entity" | "update_entity" => {
                request.identity.payload.get("process_context").cloned()
            }
            "finalize_transfer" => {
                // Context was fixed before upload. Never accept a replacement
                // binding in the finalization payload.
                let id = request
                    .identity
                    .target
                    .strip_prefix("transfer:")
                    .ok_or_else(|| business("invalid_process_context"))?;
                let transfer = self
                    .control
                    .transfer(&request.principal, id)
                    .await
                    .map_err(|_| unavailable())?;
                let target = &transfer.identity["target"];
                if kind != RecordKind::Datasets
                    || target["kind"] != "dataset_registration"
                    || target["type_code"] != type_code
                {
                    return Err(business("invalid_process_context"));
                }
                target.get("process_context").cloned()
            }
            _ => return Err(business("invalid_process_context")),
        };
        let Some(value) = value else {
            return Ok(None);
        };
        let context = dto::ProcessSubmissionContext::from_json(&value.to_string())
            .map_err(|_| business("invalid_process_context"))?;
        let process = self
            .control
            .process_definition(&context.process_id.0, Some(&context.process_revision.0))
            .await
            .map_err(|e| match e {
                openmis_coordination::management::ManagementError::Unavailable => {
                    CoordinatorError::Unavailable
                }
                _ => unavailable(),
            })?;
        let head = self
            .control
            .process_definition(&context.process_id.0, None)
            .await
            .map_err(|e| match e {
                openmis_coordination::management::ManagementError::Unavailable => {
                    CoordinatorError::Unavailable
                }
                _ => unavailable(),
            })?;
        let mut scopes = Vec::new();
        for workspace in [&process.draft.workspace, &head.draft.workspace] {
            let kind = commands::kind(&workspace.kind).map_err(|_| unavailable())?;
            scopes.push(
                workspace_scope(c, access, &request.principal, kind, &workspace.id, staging)
                    .await
                    .map_err(validation::workspace_error)?,
            );
        }
        let wire =
            representation::definition(&process).map_err(|_| CoordinatorError::Unavailable)?;
        let kind = serde_json::from_value(serde_json::Value::String(kind.name().into()))
            .map_err(|_| CoordinatorError::Invalid)?;
        process_context::select(&wire, &context, kind, type_code)
            .map_err(|e| business(e.code()))?;
        let context: SubmissionContext =
            serde_json::from_value(value.clone()).map_err(|_| CoordinatorError::Invalid)?;
        let catalog = source::load(&self.control, &process.draft).await?;
        let model = process::resolve_published(&process, &catalog).map_err(|_| incompatible())?;
        let binding = model
            .metadata
            .nodes
            .iter()
            .find(|n| n.id == context.node_id)
            .and_then(|n| n.bindings.iter().find(|b| b.binding == context.binding))
            .ok_or_else(incompatible)?;
        let required = binding
            .properties
            .iter()
            .filter(|p| p.required)
            .map(|p| {
                (
                    p.definition.r#ref.code.0.clone(),
                    p.assignment.visible_in_edit,
                )
            })
            .collect();
        let desired = source::project(&catalog, &self.repositories, binding)?;
        Ok(Some(Observation {
            context,
            process,
            head,
            desired,
            required,
            scopes,
        }))
    }
    pub(crate) async fn seal(
        &self,
        operation_id: &str,
        epoch: i64,
        observation: &Observation,
        record: &CanonicalRecord,
    ) -> Result<(), CoordinatorError> {
        let fields = observation.missing_fields(record)?;
        if !fields.is_empty() {
            let visible: Vec<_> = fields
                .into_iter()
                .filter(|f| observation.field_visible(&f.path))
                .collect();
            self.control
                .record_process_validation_fields(operation_id, epoch, &visible)
                .await
                .map_err(|_| CoordinatorError::Unavailable)?;
            return Err(business("validation_failed"));
        }
        let intent = SubmissionIntent {
            context: observation.context.clone(),
            observed_head_revision: observation.head.revision.clone(),
            entity_kind: match record {
                CanonicalRecord::Object(_) => "objects",
                CanonicalRecord::Collection(_) => "collections",
                CanonicalRecord::Dataset(_) => "datasets",
                _ => return Err(business("invalid_process_context")),
            }
            .into(),
            entity_id: record.id().into(),
            entity_revision: record.revision().into(),
        };
        self.control
            .stage_process_submission(operation_id, epoch, &intent)
            .await
            .map_err(|e| match e {
                openmis_coordination::management::ManagementError::Unavailable => {
                    CoordinatorError::Unavailable
                }
                _ => business("invalid_process_context"),
            })
    }
}
async fn workspace_scope(
    c: &mut PgConnection,
    access: &AccessDirectory,
    actor: &str,
    kind: RecordKind,
    id: &str,
    staging: Option<i64>,
) -> Result<Resource, openmis_compatibility::openbis_7_0::mutations::MutationError> {
    match staging {
        Some(now) => workspace::observe_in(c, access, actor, now, kind, id).await,
        None => workspace::workspace_in(c, access, actor, kind, id).await,
    }
}
