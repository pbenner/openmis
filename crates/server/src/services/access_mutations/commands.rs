use super::*;
use openmis_compatibility::openbis_7_0::{
    access_mutations::{AccessCommand, AccessScope, AccessSubject, parse_role},
    mutations::MutationError,
};
use openmis_contracts::{
    Wire, dto,
    values::{Nullable, Presence, StrongEtag},
};

pub(crate) fn target(kind: AccessKind, id: &str) -> String {
    format!("access:{}:{}:{id}", kind.name(), id.len())
}
fn id(request: &OperationRequest, kind: AccessKind) -> Result<String, MutationError> {
    let prefix = format!("access:{}:", kind.name());
    let (length, id) = request
        .identity
        .target
        .strip_prefix(&prefix)
        .and_then(|v| v.split_once(':'))
        .ok_or(MutationError::Invalid)?;
    if id.is_empty() || id.len() > 512 || id.contains('\0') || length != id.len().to_string() {
        return Err(MutationError::Invalid);
    }
    Ok(id.into())
}
fn collection(request: &OperationRequest, name: &str) -> Result<(), MutationError> {
    if request.identity.target == format!("access:{name}") {
        Ok(())
    } else {
        Err(MutationError::Invalid)
    }
}
fn expected(request: &OperationRequest) -> Result<String, MutationError> {
    if request.identity.preconditions.len() != 1 {
        return Err(MutationError::Precondition);
    }
    let value = request
        .identity
        .preconditions
        .get("if-match")
        .ok_or(MutationError::Precondition)?;
    let parsed = StrongEtag::parse(value).map_err(|_| MutationError::Precondition)?;
    if parsed.revision().is_empty() {
        return Err(MutationError::Precondition);
    }
    Ok(parsed.revision().into())
}
fn payload<T: Wire>(request: &OperationRequest) -> Result<T, MutationError> {
    T::from_json(&request.identity.payload.to_string()).map_err(|_| MutationError::Invalid)
}
fn optional<T>(v: Presence<T>) -> Option<T> {
    match v {
        Presence::Missing => None,
        Presence::Present(v) => Some(v),
    }
}
fn nullable<T>(v: Nullable<T>) -> Option<T> {
    match v {
        Nullable::Null => None,
        Nullable::Value(v) => Some(v),
    }
}
pub(crate) fn decode(
    request: &OperationRequest,
    bindings: &[IdentityBinding],
) -> Result<AccessCommand, MutationError> {
    let operation = request.identity.operation_id.as_str();
    if operation.starts_with("create_") && !request.identity.preconditions.is_empty() {
        return Err(MutationError::Invalid);
    }
    match operation {
        "create_identity" => {
            collection(request, "identities")?;
            let body: dto::CreateIdentityRequest = payload(request)?;
            let matching: Vec<_> = bindings
                .iter()
                .filter(|b| b.provider_id == body.provider_id && b.subject == body.provider_subject)
                .collect();
            if !matches!(matching.as_slice(),[one] if one.native_user_name==body.user_name) {
                return Err(MutationError::Forbidden);
            }
            Ok(AccessCommand::CreateIdentity {
                user_name: body.user_name,
                display_name: body.display_name,
                email: optional(body.email).and_then(nullable),
            })
        }
        "update_identity" => {
            let body: dto::UpdateIdentityRequest = payload(request)?;
            Ok(AccessCommand::UpdateIdentity {
                id: id(request, AccessKind::Identity)?,
                display_name: optional(body.display_name),
                active: optional(body.active),
                email: optional(body.email).map(nullable),
                expected_revision: expected(request)?,
            })
        }
        "create_group" => {
            collection(request, "groups")?;
            let body: dto::GroupRequest = payload(request)?;
            Ok(AccessCommand::CreateGroup {
                code: body.code,
                description: optional(body.description),
            })
        }
        "update_group" => {
            let body: dto::GroupPatch = payload(request)?;
            Ok(AccessCommand::UpdateGroup {
                id: id(request, AccessKind::Group)?,
                description: body.description,
                expected_revision: expected(request)?,
            })
        }
        "create_membership" => {
            let body: dto::CreateMembershipRequest = payload(request)?;
            Ok(AccessCommand::CreateMembership {
                group_id: id(request, AccessKind::Group)?,
                identity_id: body.identity_id.0,
            })
        }
        "create_grant" => {
            collection(request, "grants")?;
            let body: dto::CreateGrantRequest = payload(request)?;
            let subject = match body.subject.kind {
                dto::SubjectKind::Identity => AccessSubject::Identity(body.subject.id.0),
                dto::SubjectKind::Group => AccessSubject::Group(body.subject.id.0),
            };
            let scope = match body.scope {
                dto::AccessScope::Instance {} => AccessScope::Instance,
                dto::AccessScope::Space { entity_id } => AccessScope::Space(entity_id.0),
                dto::AccessScope::Project { entity_id } => AccessScope::Project(entity_id.0),
            };
            Ok(AccessCommand::CreateGrant {
                subject,
                scope,
                role: parse_role(&body.role)?,
            })
        }
        "delete_identity" | "delete_group" | "delete_membership" | "delete_grant" => {
            if request.identity.payload != serde_json::json!({}) {
                return Err(MutationError::Invalid);
            }
            let kind = match operation {
                "delete_identity" => AccessKind::Identity,
                "delete_group" => AccessKind::Group,
                "delete_membership" => AccessKind::Membership,
                _ => AccessKind::Grant,
            };
            Ok(AccessCommand::Delete {
                kind,
                id: id(request, kind)?,
                expected_revision: expected(request)?,
            })
        }
        _ => Err(MutationError::Unsupported),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openmis_coordination::operation::RequestIdentity;
    use serde_json::json;
    fn request(operation: &str, target: &str, payload: Value) -> OperationRequest {
        OperationRequest {
            principal: "2".into(),
            idempotency_key: "explicit-request-key".into(),
            identity: RequestIdentity {
                operation_id: operation.into(),
                target: target.into(),
                payload,
                preconditions: Default::default(),
            },
        }
    }
    #[test]
    fn identity_creation_requires_exact_preconfigured_provider_binding() {
        let mut input = request(
            "create_identity",
            "access:identities",
            json!({"user_name":"researcher","display_name":"Researcher","provider_id":"institution","provider_subject":"external-42"}),
        );
        let binding = IdentityBinding {
            provider_id: "institution".into(),
            subject: "external-42".into(),
            native_user_name: "researcher".into(),
        };
        assert!(decode(&input, std::slice::from_ref(&binding)).is_ok());
        assert!(matches!(decode(&input, &[]), Err(MutationError::Forbidden)));
        assert!(matches!(
            decode(&input, &[binding.clone(), binding.clone()]),
            Err(MutationError::Forbidden)
        ));
        input.identity.payload["user_name"] = json!("administrator");
        assert!(matches!(
            decode(&input, &[binding]),
            Err(MutationError::Forbidden)
        ));
    }
    #[test]
    fn conditional_changes_bind_the_exact_resource_and_strong_revision() {
        let mut input = request(
            "update_group",
            &target(AccessKind::Group, "GROUP"),
            json!({"description":"updated"}),
        );
        for revision in ["*", "W/\"revision\"", "revision", "\"\""] {
            input
                .identity
                .preconditions
                .insert("if-match".into(), revision.into());
            assert!(matches!(
                decode(&input, &[]),
                Err(MutationError::Precondition)
            ));
        }
        input
            .identity
            .preconditions
            .insert("if-match".into(), "\"revision\"".into());
        assert!(decode(&input, &[]).is_ok());
        input.identity.target = "access:group:1:GROUP".into();
        assert!(matches!(decode(&input, &[]), Err(MutationError::Invalid)));
    }
    #[test]
    fn clearing_email_is_distinct_from_leaving_it_unchanged() {
        let mut input = request(
            "update_identity",
            &target(AccessKind::Identity, "7"),
            json!({"active":false}),
        );
        input
            .identity
            .preconditions
            .insert("if-match".into(), "\"revision\"".into());
        assert!(matches!(
            decode(&input, &[]),
            Ok(AccessCommand::UpdateIdentity { email: None, .. })
        ));
        input.identity.payload["email"] = Value::Null;
        assert!(matches!(
            decode(&input, &[]),
            Ok(AccessCommand::UpdateIdentity {
                email: Some(None),
                ..
            })
        ));
    }
}
