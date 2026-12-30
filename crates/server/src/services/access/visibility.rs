use super::*;
use openmis_compatibility::openbis_7_0::records::ReadError;
use openmis_coordination::inspection::PublicOperation;
use openmis_domain::authorization::{
    AccessContext, Action, Resource, Role, Scope as GrantScope, authorize, instance_administrator,
};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Scope {
    space_id: Option<String>,
    project_id: Option<String>,
    is_internal: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Evidence {
    version: u8,
    resources: Vec<Scope>,
    targets: Vec<String>,
}
impl Scope {
    fn valid(&self) -> bool {
        let valid = |id: &Option<String>| {
            id.as_ref()
                .is_none_or(|v| v.parse::<i64>().is_ok_and(|n| n > 0 && n.to_string() == *v))
        };
        valid(&self.space_id)
            && valid(&self.project_id)
            && (self.project_id.is_none() || self.space_id.is_some())
            && !self.is_internal
    }
    fn resource(&self) -> Resource {
        Resource {
            space_id: self.space_id.clone(),
            project_id: self.project_id.clone(),
            is_internal: self.is_internal,
        }
    }
}
pub(super) fn scope_token(scope: &Resource) -> String {
    format!(
        "access-scope:{}",
        json!({"space_id":scope.space_id,"project_id":scope.project_id,"is_internal":scope.is_internal})
    )
}
fn allows(context: &AccessContext, now: i64, operation: &str, scope: &Scope) -> bool {
    if !scope.valid() || !context.identity.valid_at(now) {
        return false;
    }
    if matches!(operation, "create_grant" | "delete_grant") {
        authorize(context, Action::ManagePermissions, &scope.resource(), now).is_ok()
    } else {
        instance_administrator(context, now)
            || operation == "create_identity"
                && context
                    .grants
                    .iter()
                    .any(|g| g.role == Role::EtlServer && g.scope == GrantScope::Instance)
    }
}
impl AccessServices {
    pub async fn visible(
        &self,
        actor: &str,
        receipt: &PublicOperation,
        now: i64,
    ) -> Result<bool, AccessFailure> {
        match receipt {
            PublicOperation::Native(record) => {
                if !access_mutations::OPERATIONS.contains(&record.operation_id.as_str()) {
                    return Ok(false);
                }
                let Some(value) = &record.receipt_authorization else {
                    return Ok(false);
                };
                let Ok(evidence) = serde_json::from_value::<Evidence>(value.clone()) else {
                    return Ok(false);
                };
                if evidence.version != 1
                    || evidence.resources.len() != 1
                    || !evidence.targets.is_empty()
                {
                    return Ok(false);
                }
                self.publication
                    .authorize_operation_status(&record.id, record.revision, || async {
                        let Some(context) = self
                            .access
                            .current(actor)
                            .await
                            .map_err(|_| ReadError::Unavailable)?
                        else {
                            return Ok(false);
                        };
                        Ok(allows(
                            &context,
                            now,
                            &record.operation_id,
                            &evidence.resources[0],
                        ))
                    })
                    .await
                    .map_err(|_| AccessFailure::Unavailable)
            }
            PublicOperation::Queued(receipt) => {
                if !access_mutations::OPERATIONS.contains(&receipt.job.kind.as_str())
                    || receipt.visibility_targets.len() != 1
                {
                    return Ok(false);
                }
                let Some(scope) = receipt.visibility_targets[0]
                    .strip_prefix("access-scope:")
                    .and_then(|v| serde_json::from_str::<Scope>(v).ok())
                else {
                    return Ok(false);
                };
                let permit = self
                    .publication
                    .enter(vec![ACCESS_RESOURCE.into()])
                    .await
                    .map_err(|_| AccessFailure::Unavailable)?;
                let result = if let Some(context) = self
                    .access
                    .current(actor)
                    .await
                    .map_err(|_| AccessFailure::Unavailable)?
                {
                    allows(&context, now, &receipt.job.kind, &scope)
                } else {
                    false
                };
                self.publication
                    .finish(permit)
                    .await
                    .map_err(|_| AccessFailure::Unavailable)?;
                Ok(result)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openmis_domain::authorization::{Grant, Identity};
    #[test]
    fn retained_scope_cannot_authorize_revoked_or_wider_administration() {
        let mut context = AccessContext {
            identity: Identity {
                id: "2".into(),
                user_name: "manager".into(),
                active: true,
                expires_at: None,
            },
            grants: vec![Grant {
                role: Role::Admin,
                scope: GrantScope::Space("7".into()),
            }],
            project_authorization: true,
        };
        let local = Scope {
            space_id: Some("7".into()),
            project_id: None,
            is_internal: false,
        };
        let instance = Scope {
            space_id: None,
            project_id: None,
            is_internal: false,
        };
        assert!(allows(&context, 0, "create_grant", &local));
        assert!(!allows(&context, 0, "create_grant", &instance));
        assert!(!allows(&context, 0, "create_group", &instance));
        context.grants.clear();
        assert!(!allows(&context, 0, "delete_grant", &local));
        context.grants.push(Grant {
            role: Role::Admin,
            scope: GrantScope::Instance,
        });
        context.identity.active = false;
        assert!(!allows(&context, 0, "create_group", &instance));
    }
}
