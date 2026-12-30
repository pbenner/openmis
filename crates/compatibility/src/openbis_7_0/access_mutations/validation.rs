use super::*;
use crate::openbis_7_0::{
    mutations::{
        database_error,
        identifiers::{NativeSequence, preview_sequence_in},
        transaction,
    },
    records::ACCESS_RESOURCE,
};
use openmis_domain::{
    authorization::{Action, Grant, Scope, authorize, instance_administrator, valid_grant},
    entities::mutations::normalize_code,
};
use sqlx::PgConnection;

fn text(value: &str, maximum: usize, empty: bool) -> Result<(), MutationError> {
    if (!empty && value.is_empty()) || value.chars().count() > maximum || value.contains('\0') {
        Err(MutationError::Invalid)
    } else {
        Ok(())
    }
}
fn syntax(command: &mut AccessCommand) -> Result<(), MutationError> {
    match command {
        AccessCommand::CreateIdentity {
            user_name,
            display_name,
            email,
        } => {
            text(user_name, 256, false)?;
            text(display_name, 4096, true)?;
            if let Some(email) = email {
                text(email, 320, true)?;
            }
        }
        AccessCommand::UpdateIdentity {
            id,
            display_name,
            active,
            email,
            ..
        } => {
            key(id)?;
            if display_name.is_none() && active.is_none() && email.is_none() {
                return Err(MutationError::Invalid);
            }
            if let Some(name) = display_name {
                text(name, 4096, true)?;
            }
            if let Some(Some(email)) = email {
                text(email, 320, true)?;
            }
        }
        AccessCommand::CreateGroup { code, description } => {
            *code = normalize_code(code).map_err(|_| MutationError::Invalid)?;
            if let Some(description) = description {
                text(description, 2000, true)?;
            }
        }
        AccessCommand::UpdateGroup {
            id, description, ..
        } => {
            text(id, 256, false)?;
            text(description, 2000, true)?;
        }
        AccessCommand::CreateMembership {
            group_id,
            identity_id,
        } => {
            text(group_id, 256, false)?;
            key(identity_id)?;
        }
        AccessCommand::CreateGrant { .. } => {}
        AccessCommand::Delete { kind, id, .. } => {
            text(id, 256, false)?;
            if matches!(kind, AccessKind::Identity | AccessKind::Grant) {
                key(id)?;
            }
        }
    }
    if command
        .existing()
        .is_some_and(|(_, revision)| revision.is_empty() || revision.len() > 256)
    {
        return Err(MutationError::Precondition);
    }
    Ok(())
}
fn administrative(
    context: &AccessContext,
    now: i64,
    command: &AccessCommand,
) -> Result<(), MutationError> {
    if matches!(
        command,
        AccessCommand::CreateGrant { .. }
            | AccessCommand::Delete {
                kind: AccessKind::Grant,
                ..
            }
    ) {
        return Ok(());
    }
    if instance_administrator(context, now)
        || (matches!(command, AccessCommand::CreateIdentity { .. })
            && context
                .grants
                .iter()
                .any(|g| g.role == Role::EtlServer && g.scope == Scope::Instance))
    {
        Ok(())
    } else {
        Err(MutationError::Forbidden)
    }
}
pub(super) fn grant_scope(record: &AccessRecord) -> Result<AccessScope, MutationError> {
    let value = &record.value["scope"];
    let id = || {
        value["entity_id"]
            .as_str()
            .map(str::to_owned)
            .ok_or(MutationError::Unsupported)
    };
    match value["kind"].as_str() {
        Some("instance") => Ok(AccessScope::Instance),
        Some("space") => Ok(AccessScope::Space(id()?)),
        Some("project") => Ok(AccessScope::Project(id()?)),
        _ => Err(MutationError::Unsupported),
    }
}
fn allow_grant(
    context: &AccessContext,
    now: i64,
    role: Role,
    space: Option<i64>,
    project: Option<i64>,
) -> Result<(), MutationError> {
    // DISABLED exists in the Java DTO enum but is a computed role, excluded by
    // schema-213 authorization_role_check. Reject before consuming a sequence.
    if role == Role::Disabled {
        return Err(MutationError::Invalid);
    }
    let scope = match (space, project) {
        (None, None) => Scope::Instance,
        (Some(s), None) => Scope::Space(s.to_string()),
        (Some(s), Some(p)) => Scope::Project {
            space_id: s.to_string(),
            project_id: p.to_string(),
        },
        _ => return Err(MutationError::Invalid),
    };
    if !valid_grant(&Grant { role, scope }) {
        return Err(MutationError::Invalid);
    }
    authorize(
        context,
        Action::ManagePermissions,
        &resource(space, project),
        now,
    )
    .map_err(|_| MutationError::Forbidden)
}
impl AccessWriter {
    pub async fn validate_in(
        &self,
        c: &mut PgConnection,
        actor: &str,
        mut command: AccessCommand,
    ) -> Result<PlannedAccess, MutationError> {
        syntax(&mut command)?;
        let actor_key = key(actor)?;
        transaction::lock_access(c, true).await?;
        let (context, now) = transaction::context(c, &self.access, actor).await?;
        administrative(&context, now, &command)?;
        // Scope lookup and deletion must remain stable until native prepare.
        sqlx::query("LOCK TABLE spaces,projects IN SHARE MODE NOWAIT")
            .execute(&mut *c)
            .await
            .map_err(database_error)?;
        let before = if let Some((id, _)) = command.existing() {
            let record = get_in(c, command.kind(), id)
                .await?
                .ok_or(MutationError::NotFound)?;
            Some(record)
        } else {
            None
        };
        let mut person = None;
        let mut group = None;
        let mut space = None;
        let mut project = None;
        let sequence = match &command {
            AccessCommand::CreateIdentity { user_name, .. } => {
                let exists: bool =
                    sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM persons WHERE user_id=$1)")
                        .bind(user_name)
                        .fetch_one(&mut *c)
                        .await
                        .map_err(database_error)?;
                if exists {
                    return Err(MutationError::Conflict);
                }
                Some(NativeSequence::Person)
            }
            AccessCommand::CreateGroup { code, .. } => {
                let exists: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM authorization_groups WHERE code=$1)",
                )
                .bind(code)
                .fetch_one(&mut *c)
                .await
                .map_err(database_error)?;
                if exists {
                    return Err(MutationError::Conflict);
                }
                Some(NativeSequence::AuthorizationGroup)
            }
            AccessCommand::CreateMembership {
                group_id,
                identity_id,
            } => {
                person = query::subject(c, &AccessSubject::Identity(identity_id.clone()))
                    .await?
                    .0;
                group = query::subject(c, &AccessSubject::Group(group_id.clone()))
                    .await?
                    .1;
                let exists:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM authorization_group_persons WHERE ag_id=$1 AND pers_id=$2)").bind(group).bind(person).fetch_one(&mut *c).await.map_err(database_error)?;
                if exists {
                    return Err(MutationError::Conflict);
                }
                None
            }
            AccessCommand::CreateGrant {
                subject,
                role,
                scope,
            } => {
                (space, project) = query::scope(c, scope).await?;
                allow_grant(&context, now, *role, space, project)?;
                (person, group) = query::subject(c, subject).await?;
                let exists:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM role_assignments WHERE role_code=$1 AND pers_id_grantee IS NOT DISTINCT FROM $2 AND ag_id_grantee IS NOT DISTINCT FROM $3 AND space_id IS NOT DISTINCT FROM $4 AND project_id IS NOT DISTINCT FROM $5)").bind(role_code(*role)).bind(person).bind(group).bind(if project.is_none(){space}else{None}).bind(project).fetch_one(&mut *c).await.map_err(database_error)?;
                if exists {
                    return Err(MutationError::Conflict);
                }
                Some(NativeSequence::RoleAssignment)
            }
            AccessCommand::Delete {
                kind: AccessKind::Grant,
                ..
            } => {
                let old = before.as_ref().ok_or(MutationError::NotFound)?;
                (space, project) = query::scope(c, &grant_scope(old)?).await?;
                allow_grant(
                    &context,
                    now,
                    parse_role(
                        old.value["role"]
                            .as_str()
                            .ok_or(MutationError::Unsupported)?,
                    )?,
                    space,
                    project,
                )?;
                None
            }
            AccessCommand::Delete {
                kind: AccessKind::Group,
                ..
            } => Some(NativeSequence::MetadataEvent),
            _ => None,
        };
        if let Some((_, expected)) = command.existing()
            && before
                .as_ref()
                .is_none_or(|record| record.revision != expected)
        {
            return Err(MutationError::Precondition);
        }
        let mut sequences = Vec::new();
        let mut allocated = Vec::new();
        let mut allocated_key = None;
        let mut event = None;
        if let Some(sequence) = sequence {
            let preview = preview_sequence_in(c, sequence, 1).await?;
            let value = preview.values()[0];
            allocated.push(format!("{}:{value}", sequence.name()));
            if sequence == NativeSequence::MetadataEvent {
                event = Some(value);
            } else {
                allocated_key = Some(value);
            }
            sequences.push(preview);
        }
        let id = match &command {
            AccessCommand::CreateGroup { code, .. } => code.clone(),
            AccessCommand::CreateMembership { .. } => format!(
                "{}:{}",
                group.ok_or(MutationError::Invalid)?,
                person.ok_or(MutationError::Invalid)?
            ),
            AccessCommand::CreateIdentity { .. } | AccessCommand::CreateGrant { .. } => {
                allocated_key.ok_or(MutationError::Invalid)?.to_string()
            }
            _ => command
                .existing()
                .ok_or(MutationError::Invalid)?
                .0
                .to_owned(),
        };
        let scopes = vec![ACCESS_RESOURCE.into()];
        let seal = TransactionSeal::capture(c).await?;
        Ok(PlannedAccess {
            command,
            actor: actor.into(),
            actor_key,
            actor_before: context,
            actor_after: None,
            directory: self.access.clone(),
            id,
            key: allocated_key,
            person,
            group,
            space,
            project,
            event,
            before,
            after: None,
            sequences,
            allocated,
            scopes,
            seal,
            applied: false,
        })
    }
}

/// Read-only admission check. The caller supplies its publication-protected
/// snapshot; the worker repeats all checks under native locks before writing.
pub async fn authorize_in(
    c: &mut PgConnection,
    access: &AccessDirectory,
    actor: &str,
    command: &AccessCommand,
    now: i64,
) -> Result<Resource, MutationError> {
    let mut command = command.clone();
    syntax(&mut command)?;
    let context = access
        .current_in(c, actor)
        .await
        .map_err(|_| MutationError::Unavailable)?
        .filter(|context| context.identity.valid_at(now))
        .ok_or(MutationError::Forbidden)?;
    administrative(&context, now, &command)?;
    let before = if let Some((id, _)) = command.existing() {
        Some(
            get_in(c, command.kind(), id)
                .await?
                .ok_or(MutationError::NotFound)?,
        )
    } else {
        None
    };
    let (space, project) = match &command {
        AccessCommand::CreateGrant {
            subject,
            role,
            scope,
        } => {
            let (space, project) = query::scope(c, scope).await?;
            allow_grant(&context, now, *role, space, project)?;
            query::subject(c, subject).await?;
            (space, project)
        }
        AccessCommand::Delete {
            kind: AccessKind::Grant,
            ..
        } => {
            let record = before.as_ref().ok_or(MutationError::NotFound)?;
            let (space, project) = query::scope(c, &grant_scope(record)?).await?;
            let role = parse_role(
                record.value["role"]
                    .as_str()
                    .ok_or(MutationError::Unsupported)?,
            )?;
            allow_grant(&context, now, role, space, project)?;
            (space, project)
        }
        AccessCommand::CreateMembership {
            group_id,
            identity_id,
        } => {
            query::subject(c, &AccessSubject::Group(group_id.clone())).await?;
            query::subject(c, &AccessSubject::Identity(identity_id.clone())).await?;
            (None, None)
        }
        _ => (None, None),
    };
    if let Some((_, expected)) = command.existing()
        && before
            .as_ref()
            .is_none_or(|record| record.revision != expected)
    {
        return Err(MutationError::Precondition);
    }
    Ok(resource(space, project))
}
