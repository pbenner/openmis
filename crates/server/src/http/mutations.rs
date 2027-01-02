//! Durable request submission only. API replicas never receive native writer
//! credentials. Locked revision/business checks run in the registered worker.
use super::{
    ServiceState, TraceId, auth,
    native::{self, Failure},
    operations,
};
use axum::{body::to_bytes, extract::Request, http::HeaderMap, response::Response};
use openmis_compatibility::openbis_7_0::{
    records::{RecordKind, query_resource, record_resource},
    relations::NativeRelationKey,
};
use openmis_contracts::{Wire, dto, values::StrongEtag};
use openmis_coordination::{
    jobs::{JobError, Submission},
    operation::{OperationRequest, RequestIdentity},
};
use serde_json::{Value, json};
use std::{collections::BTreeMap, sync::Arc};

#[derive(Clone, Copy)]
pub(super) enum Action {
    Create,
    Update,
    Delete,
    Restore,
    Lifecycle,
    CreateRelation,
    DeleteRelation,
}
impl Action {
    fn name(self) -> &'static str {
        match self {
            Self::Create => "create_entity",
            Self::Update => "update_entity",
            Self::Delete => "delete_entity",
            Self::Restore => "restore_entity",
            Self::Lifecycle => "change_entity_lifecycle",
            Self::CreateRelation => "create_relation",
            Self::DeleteRelation => "delete_relation",
        }
    }
    fn conditional(self) -> bool {
        !matches!(self, Self::Create | Self::CreateRelation)
    }
}
pub(super) fn header<'a>(headers: &'a HeaderMap, name: &str) -> Result<Option<&'a str>, Failure> {
    let mut all = headers.get_all(name).iter();
    let first = all
        .next()
        .map(|v| v.to_str().map_err(|_| Failure::Invalid))
        .transpose()?;
    if all.next().is_some() {
        return Err(Failure::Invalid);
    }
    Ok(first)
}
fn body<T: Wire>(text: &str, guided: bool) -> Result<Value, Failure> {
    let value = T::from_json(text).map_err(|_| Failure::Invalid)?;
    let value = serde_json::to_value(value).map_err(|_| Failure::Unavailable)?;
    // Admission must match the configured worker; ordinary assembly fails closed.
    if !guided && value.get("process_context").is_some() {
        return Err(Failure::UnsupportedContext);
    }
    Ok(value)
}
fn references(payload: &Value, targets: &mut Vec<String>) -> Result<(), Failure> {
    let Some(properties) = payload.get("properties").and_then(Value::as_object) else {
        return Ok(());
    };
    for property in properties.values() {
        let members = if property["kind"] == "array" {
            property["values"]
                .as_array()
                .cloned()
                .ok_or(Failure::Invalid)?
        } else {
            vec![property.clone()]
        };
        for value in members {
            if value["kind"] == "object" {
                let id = value["value"]["id"].as_str().ok_or(Failure::Invalid)?;
                if value["value"]["kind"] != "objects" {
                    return Err(Failure::Invalid);
                }
                targets.push(record_resource(RecordKind::Objects, id));
                if targets.len() > 256 {
                    return Err(Failure::Capacity);
                }
            }
        }
    }
    Ok(())
}

fn placement(payload: &Value, targets: &mut Vec<String>) -> Result<(), Failure> {
    if let Some(p) = payload.get("placement") {
        let kind = match p["kind"].as_str() {
            Some("shared") => return Ok(()),
            Some("space") => RecordKind::Spaces,
            Some("project") => RecordKind::Projects,
            Some("collection") => RecordKind::Collections,
            Some("object") => RecordKind::Objects,
            _ => return Err(Failure::Invalid),
        };
        targets.push(record_resource(
            kind,
            p["parent_id"].as_str().ok_or(Failure::Invalid)?,
        ));
    }
    Ok(())
}
pub(super) fn job_error(error: JobError) -> Failure {
    match error {
        JobError::Invalid => Failure::Invalid,
        JobError::Conflict => Failure::Conflict,
        JobError::Capacity => Failure::Capacity,
        JobError::StaleClaim => Failure::Closed,
        JobError::Unavailable => Failure::Unavailable,
    }
}

pub(super) async fn submit(
    state: Arc<ServiceState>,
    action: Action,
    path: Result<(Option<String>, Option<String>), Failure>,
    request: Request,
) -> Response {
    let trace = request
        .extensions()
        .get::<TraceId>()
        .expect("admission trace")
        .clone();
    let auth = match auth::authenticate(&state, request.headers(), true).await {
        Ok(auth) => auth,
        Err(e) => return e.response(&trace),
    };
    let result = async {
        let (kind, id) = path?;
        let kind = kind.as_deref().map(native::kind).transpose()?;
        if let Some(id) = &id {
            native::id(id)?;
        }
        native::query(request.uri().query(), &[])?;
        let key = header(request.headers(), "idempotency-key")?
            .ok_or(Failure::Invalid)?
            .to_owned();
        if !(16..=128).contains(&key.len()) || key.contains('\0') {
            return Err(Failure::Invalid);
        }
        let mut preconditions = BTreeMap::new();
        if action.conditional() {
            let etag =
                StrongEtag::parse(header(request.headers(), "if-match")?.ok_or(Failure::Required)?)
                    .map_err(|_| Failure::Invalid)?;
            preconditions.insert("if-match".into(), etag.to_string());
        } else if header(request.headers(), "if-match")?.is_some() {
            return Err(Failure::Invalid);
        }
        if !matches!(action, Action::Delete | Action::DeleteRelation) {
            let media = header(request.headers(), "content-type")?.ok_or(Failure::MediaType)?;
            if !media
                .split(';')
                .next()
                .is_some_and(|v| v.trim().eq_ignore_ascii_case("application/json"))
            {
                return Err(Failure::MediaType);
            }
        }
        let bytes = to_bytes(request.into_body(), state.settings.max_request_bytes)
            .await
            .map_err(|_| Failure::Capacity)?;
        let text = std::str::from_utf8(&bytes).map_err(|_| Failure::Invalid)?;
        let payload = match action {
            Action::Create => body::<dto::CreateEntityRequest>(text, state.guided_submissions)?,
            Action::Update => body::<dto::UpdateEntityRequest>(text, state.guided_submissions)?,
            Action::Restore => body::<dto::RestoreEntityRequest>(text, state.guided_submissions)?,
            Action::Lifecycle => body::<dto::LifecycleRequest>(text, state.guided_submissions)?,
            Action::CreateRelation => {
                body::<dto::CreateRelationRequest>(text, state.guided_submissions)?
            }
            Action::Delete | Action::DeleteRelation => {
                if !bytes.is_empty() {
                    return Err(Failure::Invalid);
                }
                json!({})
            }
        };
        if state.standalone.is_some() {
            use openmis_domain::authorization::{Action as Permission, Resource, authorize};
            if !matches!(action, Action::Create) || !matches!(kind, Some(RecordKind::Spaces)) {
                return Err(Failure::Unsupported);
            }
            authorize(
                &auth.access,
                Permission::Write,
                &Resource {
                    space_id: None,
                    project_id: None,
                    is_internal: false,
                },
                auth.session.server_now,
            )
            .map_err(|_| Failure::NotFound)?;
            openmis_compatibility::standalone::spaces::validate(&payload)
                .ok_or(Failure::Invalid)?;
            let queue = state.mutation_queue.as_ref().ok_or(Failure::Closed)?;
            let operation = OperationRequest {
                principal: auth.identity.identity.id.clone(),
                idempotency_key: key,
                identity: RequestIdentity {
                    operation_id: action.name().into(),
                    target: crate::services::standalone::COLLECTION.into(),
                    payload,
                    preconditions,
                },
            };
            let mut job = match queue.submit(operation).await.map_err(job_error)? {
                Submission::ExistingOperation(op) => return Ok(op.id),
                Submission::Job(job) => job,
            };
            // A retry can recover the same request if its worker has not linked
            // an operation before the bounded HTTP wait expires.
            for _ in 0..100 {
                if let Some(id) = job.operation_id {
                    return Ok(id);
                }
                if job.state == openmis_coordination::jobs::JobState::Rejected {
                    return Err(match job.error_code.as_deref() {
                        Some("conflict") => Failure::Conflict,
                        _ => Failure::Invalid,
                    });
                }
                tokio::time::sleep(std::time::Duration::from_millis(25)).await;
                job = queue
                    .get_for(&auth.identity.identity.id, &job.id)
                    .await
                    .map_err(job_error)?
                    .ok_or(Failure::Unavailable)?;
            }
            return Err(Failure::Unavailable);
        }
        let mut targets = vec![];
        let target = match action {
            Action::Create => {
                targets.push("native:definitions".into());
                query_resource(kind.ok_or(Failure::Invalid)?)
            }
            Action::CreateRelation => {
                for field in ["source", "target"] {
                    let endpoint = &payload[field];
                    let kind = native::kind(endpoint["kind"].as_str().ok_or(Failure::Invalid)?)?;
                    if matches!(kind, RecordKind::Spaces | RecordKind::Projects) {
                        return Err(Failure::Unsupported);
                    }
                    targets.push(record_resource(
                        kind,
                        endpoint["id"].as_str().ok_or(Failure::Invalid)?,
                    ));
                }
                "relations".into()
            }
            Action::DeleteRelation => {
                let id = id.as_deref().ok_or(Failure::Invalid)?;
                NativeRelationKey::parse(id).map_err(|_| Failure::Invalid)?;
                let target = format!("relation:{id}");
                targets.push(target.clone());
                target
            }
            _ => {
                let target = record_resource(
                    kind.ok_or(Failure::Invalid)?,
                    id.as_deref().ok_or(Failure::Invalid)?,
                );
                targets.push(target.clone());
                target
            }
        };
        placement(&payload, &mut targets)?;
        references(&payload, &mut targets)?;
        let queue = state.mutation_queue.as_ref().ok_or(Failure::Closed)?;
        let operation = OperationRequest {
            principal: auth.identity.identity.id.clone(),
            idempotency_key: key,
            identity: RequestIdentity {
                operation_id: action.name().into(),
                target,
                payload,
                preconditions,
            },
        };
        let identity = |submission| match submission {
            Submission::Job(job) => job.id,
            Submission::ExistingOperation(record) => record.id,
        };
        if let Some(existing) = queue.lookup_request(&operation).await.map_err(job_error)? {
            return Ok(identity(existing));
        }
        let visible = native::service(&state)?
            .visible_targets(&auth.access, auth.session.server_now, &targets)
            .await;
        if !matches!(visible, Ok(true)) {
            // Admission may have raced the read, or its publication barrier may
            // have appeared. The existing receipt supplies its retained scope.
            if let Some(existing) = queue.lookup_request(&operation).await.map_err(job_error)? {
                return Ok(identity(existing));
            }
            visible?;
            return Err(Failure::NotFound);
        }
        let submitted = queue
            .submit_visible(operation, targets)
            .await
            .map_err(job_error)?;
        Ok(match submitted {
            Submission::Job(job) => job.id,
            Submission::ExistingOperation(record) => record.id,
        })
    }
    .await;
    match result {
        Ok(id) => operations::accepted(&state, &auth, &id, &trace)
            .await
            .unwrap_or_else(|e| e.response(&trace)),
        Err(e) => e.response(&trace),
    }
}

#[cfg(test)]
mod context_tests {
    use super::*;

    #[test]
    fn optional_context_is_rejected_until_guidance_is_assembled() {
        let cases: Vec<Value> =
            serde_json::from_str(include_str!("../../../../tests/contracts/wire-cases.json"))
                .unwrap();
        for (name, create) in [
            ("guided_CreateEntityRequest", true),
            ("guided_UpdateEntityRequest", false),
        ] {
            let input = cases.iter().find(|c| c["name"] == name).unwrap()["value"].to_string();
            let result = if create {
                body::<dto::CreateEntityRequest>(&input, false)
            } else {
                body::<dto::UpdateEntityRequest>(&input, false)
            };
            assert_eq!(result.unwrap_err(), Failure::UnsupportedContext);
            let accepted = if create {
                body::<dto::CreateEntityRequest>(&input, true)
            } else {
                body::<dto::UpdateEntityRequest>(&input, true)
            }
            .unwrap();
            assert_eq!(accepted, serde_json::from_str::<Value>(&input).unwrap());
        }
        assert!(body::<dto::CreateEntityRequest>(r#"{"code":"S"}"#, false).is_ok());
        assert!(body::<dto::UpdateEntityRequest>(r#"{"description":""}"#, false).is_ok());
    }
}
