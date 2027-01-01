//! Canonical identity and access inputs. Adapters supply a fresh snapshot; this
//! module has no environment, database, clock or provider dependencies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub id: String,
    pub user_name: String,
    pub active: bool,
    pub expires_at: Option<i64>,
}
impl Identity {
    pub fn valid_at(&self, now: i64) -> bool {
        self.active && self.expires_at.is_none_or(|expires| now < expires)
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    Instance,
    Space(String),
    Project {
        space_id: String,
        project_id: String,
    },
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Disabled,
    Admin,
    User,
    PowerUser,
    Observer,
    EtlServer,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grant {
    pub role: Role,
    pub scope: Scope,
}
#[derive(Debug, Clone)]
pub struct AccessContext {
    pub identity: Identity,
    pub grants: Vec<Grant>,
    pub project_authorization: bool,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resource {
    pub space_id: Option<String>,
    pub project_id: Option<String>,
    pub is_internal: bool,
}

/// Research-record rights. Entity adapters add native lifecycle/type constraints;
/// a generic Write check never authorizes delete, freeze or metadata administration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Read,
    Write,
    Delete,
    Freeze,
    ManagePermissions,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Denial {
    Unauthenticated,
    Forbidden,
    NotFound,
}
impl std::fmt::Display for Denial {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Unauthenticated => "Authentication required",
            Self::Forbidden => "Action not permitted",
            Self::NotFound => "Resource unavailable",
        })
    }
}
impl std::error::Error for Denial {}

pub fn valid_grant(grant: &Grant) -> bool {
    match &grant.scope {
        Scope::Instance => matches!(
            grant.role,
            Role::Disabled | Role::Admin | Role::Observer | Role::EtlServer
        ),
        Scope::Space(id) => !id.is_empty() && grant.role != Role::Disabled,
        Scope::Project {
            space_id,
            project_id,
        } => {
            !space_id.is_empty()
                && !project_id.is_empty()
                && matches!(
                    grant.role,
                    Role::Admin | Role::PowerUser | Role::User | Role::Observer
                )
        }
    }
}
pub fn instance_administrator(context: &AccessContext, now: i64) -> bool {
    context.identity.valid_at(now)
        && context
            .grants
            .iter()
            .any(|grant| grant.role == Role::Admin && grant.scope == Scope::Instance)
}
fn sufficient(grant: &Grant, action: Action) -> bool {
    if !valid_grant(grant) {
        return false;
    }
    match action {
        Action::Read => grant.role != Role::Disabled,
        Action::Write => matches!(
            grant.role,
            Role::Admin | Role::PowerUser | Role::User | Role::EtlServer
        ),
        Action::Delete => matches!(grant.role, Role::Admin | Role::PowerUser | Role::EtlServer),
        Action::Freeze => {
            grant.role == Role::Admin && !matches!(grant.scope, Scope::Project { .. })
        }
        Action::ManagePermissions => grant.role == Role::Admin,
    }
}
fn contains(context: &AccessContext, grant: &Grant, resource: &Resource, action: Action) -> bool {
    if resource.project_id.is_some() && resource.space_id.is_none() {
        return false;
    }
    // Native shared research records have no space/project. Reads are visible to
    // eligible scoped roles; changes require an eligible instance-level grant.
    if resource.space_id.is_none() {
        return action == Action::Read || grant.scope == Scope::Instance;
    }
    match &grant.scope {
        Scope::Instance => true,
        Scope::Space(space) => resource.space_id.as_ref() == Some(space),
        Scope::Project {
            space_id,
            project_id,
        } => {
            context.project_authorization
                && resource.space_id.as_ref() == Some(space_id)
                && resource.project_id.as_ref() == Some(project_id)
        }
    }
}
pub fn authorize(
    context: &AccessContext,
    action: Action,
    resource: &Resource,
    now: i64,
) -> Result<(), Denial> {
    if !context.identity.valid_at(now) {
        return Err(Denial::Unauthenticated);
    }
    if resource.is_internal && action != Action::Read {
        return Err(Denial::Forbidden);
    }
    if context
        .grants
        .iter()
        .any(|grant| sufficient(grant, action) && contains(context, grant, resource, action))
    {
        Ok(())
    } else {
        Err(Denial::Forbidden)
    }
}
pub fn authorize_visible(
    context: &AccessContext,
    resource: Option<&Resource>,
    action: Action,
    now: i64,
) -> Result<(), Denial> {
    if !context.identity.valid_at(now) {
        return Err(Denial::Unauthenticated);
    }
    let resource = resource.ok_or(Denial::NotFound)?;
    authorize(context, Action::Read, resource, now).map_err(|_| Denial::NotFound)?;
    authorize(context, action, resource, now)
}
pub fn operation_visible(
    context: &AccessContext,
    principal: &str,
    targets: &[Resource],
    now: i64,
) -> bool {
    context.identity.valid_at(now)
        && (context.identity.id == principal || instance_administrator(context, now))
        && targets
            .iter()
            .all(|target| authorize(context, Action::Read, target, now).is_ok())
}
/// Metadata definitions are distinct from shared research records. Scoped readers
/// cannot gain metadata-edit rights from their record Write permission.
pub fn authorize_definition(
    context: &AccessContext,
    action: Action,
    internal: bool,
    now: i64,
) -> Result<(), Denial> {
    if !context.identity.valid_at(now) {
        return Err(Denial::Unauthenticated);
    }
    if internal {
        return if action == Action::Read && instance_administrator(context, now) {
            Ok(())
        } else {
            Err(Denial::NotFound)
        };
    }
    if action == Action::Read {
        if context
            .grants
            .iter()
            .any(|grant| sufficient(grant, Action::Read))
        {
            Ok(())
        } else {
            Err(Denial::NotFound)
        }
    } else if instance_administrator(context, now) {
        Ok(())
    } else {
        Err(Denial::Forbidden)
    }
}
/// Check every relationship target/file owner before exposing an error or result.
/// Callers specify each required right; a reciprocal link may require two writes.
pub fn authorize_targets(
    context: &AccessContext,
    targets: &[(Option<&Resource>, Action)],
    now: i64,
) -> Result<(), Denial> {
    for (resource, _) in targets {
        authorize_visible(context, *resource, Action::Read, now)?;
    }
    for (resource, action) in targets {
        authorize_visible(context, *resource, *action, now)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn context(role: Role, scope: Scope) -> AccessContext {
        AccessContext {
            identity: Identity {
                id: "u".into(),
                user_name: "user".into(),
                active: true,
                expires_at: None,
            },
            grants: vec![Grant { role, scope }],
            project_authorization: true,
        }
    }
    fn record() -> Resource {
        Resource {
            space_id: Some("s".into()),
            project_id: Some("p".into()),
            is_internal: false,
        }
    }
    #[test]
    fn native_role_levels_distinguish_edit_delete_and_freeze() {
        let target = record();
        let user = context(Role::User, Scope::Space("s".into()));
        assert!(authorize(&user, Action::Write, &target, 0).is_ok());
        assert!(authorize(&user, Action::Delete, &target, 0).is_err());
        let power = context(
            Role::PowerUser,
            Scope::Project {
                space_id: "s".into(),
                project_id: "p".into(),
            },
        );
        assert!(authorize(&power, Action::Delete, &target, 0).is_ok());
        assert!(authorize(&power, Action::Freeze, &target, 0).is_err());
        let project_admin = context(
            Role::Admin,
            Scope::Project {
                space_id: "s".into(),
                project_id: "p".into(),
            },
        );
        assert!(authorize(&project_admin, Action::Freeze, &target, 0).is_err());
        assert!(
            authorize(
                &context(Role::Admin, Scope::Space("s".into())),
                Action::Freeze,
                &target,
                0
            )
            .is_ok()
        );
    }
    #[test]
    fn overlapping_space_and_project_grants_are_additive_only_within_scope() {
        let project = Scope::Project {
            space_id: "s".into(),
            project_id: "p".into(),
        };
        let sibling = Resource {
            project_id: Some("other".into()),
            ..record()
        };
        for (space_role, project_role) in
            [(Role::Admin, Role::Observer), (Role::Observer, Role::Admin)]
        {
            let mut user = context(space_role, Scope::Space("s".into()));
            user.grants.push(Grant {
                role: project_role,
                scope: project.clone(),
            });
            for _ in 0..2 {
                assert!(authorize(&user, Action::Write, &record(), 0).is_ok());
                assert_eq!(
                    authorize(&user, Action::Write, &sibling, 0).is_ok(),
                    space_role == Role::Admin
                );
                user.grants.reverse();
            }
        }
    }

    #[test]
    fn shared_records_do_not_turn_space_write_access_into_instance_write_access() {
        let shared = Resource {
            space_id: None,
            project_id: None,
            is_internal: false,
        };
        let user = context(Role::User, Scope::Space("s".into()));
        assert!(authorize(&user, Action::Read, &shared, 0).is_ok());
        assert!(authorize(&user, Action::Write, &shared, 0).is_err());
        assert!(
            authorize(
                &context(Role::EtlServer, Scope::Instance),
                Action::Write,
                &shared,
                0
            )
            .is_ok()
        );
        assert!(
            authorize(
                &context(Role::Disabled, Scope::Instance),
                Action::Read,
                &shared,
                0
            )
            .is_err()
        );
    }
    #[test]
    fn metadata_and_hidden_targets_do_not_inherit_general_record_rights() {
        let user = context(Role::User, Scope::Space("s".into()));
        assert!(authorize_definition(&user, Action::Read, false, 0).is_ok());
        assert!(authorize_definition(&user, Action::Write, false, 0).is_err());
        assert_eq!(
            authorize_definition(&user, Action::Read, true, 0),
            Err(Denial::NotFound)
        );
        let own = record();
        let hidden = Resource {
            space_id: Some("other".into()),
            project_id: None,
            is_internal: false,
        };
        assert_eq!(
            authorize_targets(
                &user,
                &[(Some(&own), Action::Write), (Some(&hidden), Action::Read)],
                0
            ),
            Err(Denial::NotFound)
        );
    }
    #[test]
    fn invalid_scope_role_pairs_and_revocation_never_authorize() {
        let target = record();
        let mut user = context(Role::User, Scope::Instance);
        assert!(authorize(&user, Action::Write, &target, 0).is_err());
        user.grants = vec![Grant {
            role: Role::Admin,
            scope: Scope::Instance,
        }];
        user.identity.expires_at = Some(1);
        assert!(authorize(&user, Action::Read, &target, 0).is_ok());
        assert_eq!(
            authorize(&user, Action::Read, &target, 1),
            Err(Denial::Unauthenticated)
        );
        user.identity.expires_at = None;
        user.grants.clear();
        assert!(!operation_visible(&user, "u", &[target], 0));
    }
}
