use super::{plan::Plan, *};
use openmis_compatibility::openbis_7_0::{receipts, records::RecordKind};
use openmis_domain::authorization::{AccessContext, Action, Resource, authorize};
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;

#[derive(Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
struct Scope {
    space_id: Option<String>,
    project_id: Option<String>,
    is_internal: bool,
}
impl From<&Resource> for Scope {
    fn from(r: &Resource) -> Self {
        Self {
            space_id: r.space_id.clone(),
            project_id: r.project_id.clone(),
            is_internal: r.is_internal,
        }
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Authorization {
    version: u8,
    resources: Vec<Scope>,
    #[serde(default)]
    targets: Vec<String>,
}
pub(crate) fn record_target(target: &str) -> Option<(RecordKind, &str)> {
    let mut parts = target.splitn(4, ':');
    if parts.next()? != "record" {
        return None;
    }
    let kind = commands::kind(parts.next()?).ok()?;
    let size = parts.next()?;
    let id = parts.next()?;
    (size == id.len().to_string() && !id.is_empty() && id.len() <= 512 && !id.contains('\0'))
        .then_some((kind, id))
}
pub(super) async fn capture(
    c: &mut PgConnection,
    plan: &Plan,
) -> Result<serde_json::Value, CoordinatorError> {
    capture_scopes(c, plan.creation_scope(), plan.scopes()).await
}
pub(crate) async fn capture_scopes(
    c: &mut PgConnection,
    creation_scope: Option<&Resource>,
    scopes: Vec<String>,
) -> Result<serde_json::Value, CoordinatorError> {
    let mut resources = std::collections::BTreeSet::new();
    let mut targets = Vec::new();
    if let Some(scope) = creation_scope {
        resources.insert(Scope::from(scope));
    }
    for target in scopes {
        if let Some((kind, id)) = record_target(&target)
            && let Some(scope) = receipts::scope_in(c, kind, id).await.map_err(failure)?
        {
            resources.insert(Scope::from(&scope));
            targets.push(target);
        }
    }
    if resources.is_empty() || resources.len() > 256 {
        return Err(CoordinatorError::Invalid);
    }
    serde_json::to_value(Authorization {
        version: 1,
        resources: resources.into_iter().collect(),
        targets,
    })
    .map_err(|_| CoordinatorError::Invalid)
}
pub(crate) fn retained_targets(value: &serde_json::Value) -> Option<Vec<String>> {
    let evidence: Authorization = serde_json::from_value(value.clone()).ok()?;
    (evidence.version == 1
        && !evidence.targets.is_empty()
        && evidence.targets.len() <= 256
        && evidence.targets.iter().all(|t| record_target(t).is_some()))
    .then_some(evidence.targets)
}
pub(crate) fn authorized(value: &serde_json::Value, context: &AccessContext, now: i64) -> bool {
    let Ok(evidence) = serde_json::from_value::<Authorization>(value.clone()) else {
        return false;
    };
    evidence.version == 1
        && !evidence.resources.is_empty()
        && evidence.resources.len() <= 256
        && evidence.resources.into_iter().all(|scope| {
            let valid = |id: &Option<String>| {
                id.as_ref()
                    .is_none_or(|id| id.parse::<i64>().is_ok_and(|n| n > 0) && id.len() <= 20)
            };
            valid(&scope.space_id)
                && valid(&scope.project_id)
                && authorize(
                    context,
                    Action::Read,
                    &Resource {
                        space_id: scope.space_id,
                        project_id: scope.project_id,
                        is_internal: scope.is_internal,
                    },
                    now,
                )
                .is_ok()
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use openmis_domain::authorization::{Grant, Identity, Role, Scope as GrantScope};
    #[test]
    fn retained_scope_requires_every_current_grant_and_never_grants_access_itself() {
        let scope =
            |space| serde_json::json!({"space_id":space,"project_id":null,"is_internal":false});
        let evidence = serde_json::json!({"version":1,"resources":[scope("31"),scope("32")]});
        let mut context = AccessContext {
            identity: Identity {
                id: "7".into(),
                user_name: "reader".into(),
                active: true,
                expires_at: None,
            },
            grants: vec![Grant {
                role: Role::Observer,
                scope: GrantScope::Space("31".into()),
            }],
            project_authorization: true,
        };
        assert!(!authorized(&evidence, &context, 1));
        context.grants.push(Grant {
            role: Role::Observer,
            scope: GrantScope::Space("32".into()),
        });
        assert!(authorized(&evidence, &context, 1));
        context.identity.expires_at = Some(1);
        assert!(!authorized(&evidence, &context, 1));
        context.identity.expires_at = None;
        context.grants.clear();
        assert!(!authorized(&evidence, &context, 1));
        context.grants.push(Grant {
            role: Role::Admin,
            scope: GrantScope::Instance,
        });
        assert!(authorized(&evidence, &context, 1));
        for invalid in [
            serde_json::json!({"version":2,"resources":[scope("31")]}),
            serde_json::json!({"version":1,"resources":[]}),
            serde_json::json!({"version":1,"resources":[scope("not-a-native-key")]}),
        ] {
            assert!(!authorized(&invalid, &context, 1));
        }
    }
}
