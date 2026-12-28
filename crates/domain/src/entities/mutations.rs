//! Operation-specific native record permissions. The adapter must additionally
//! check native scope/lifecycle, configured capability restrictions and models.
use crate::authorization::{
    AccessContext, Action, Denial, Grant, Resource, Role, Scope, authorize, valid_grant,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordClass {
    Space,
    Project,
    Collection,
    Object,
    Dataset,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Create,
    Update,
    Delete,
    Restore,
    Archive,
    Unarchive,
}

fn threshold(grant: &Grant, kind: RecordClass, change: Change) -> bool {
    // Executable native lifecycle annotations use the same scoped hierarchy:
    // research deletion/archive require POWER_USER; restore/unarchive allow USER.
    // Empty project/space deletion retains its organization-specific threshold.
    let (kind, change) = match change {
        Change::Delete if matches!(kind, RecordClass::Space | RecordClass::Project) => {
            (kind, Change::Update)
        }
        Change::Delete | Change::Archive => (RecordClass::Dataset, Change::Update),
        Change::Restore | Change::Unarchive => (RecordClass::Object, Change::Update),
        other => (kind, other),
    };
    if !valid_grant(grant) {
        return false;
    }
    match &grant.scope {
        Scope::Instance => matches!(grant.role, Role::Admin | Role::EtlServer),
        Scope::Space(_) => match kind {
            RecordClass::Space => matches!(grant.role, Role::Admin | Role::EtlServer),
            RecordClass::Project => {
                matches!(grant.role, Role::Admin | Role::EtlServer | Role::PowerUser)
            }
            RecordClass::Dataset if change == Change::Update => {
                matches!(grant.role, Role::Admin | Role::EtlServer | Role::PowerUser)
            }
            _ => matches!(
                grant.role,
                Role::Admin | Role::EtlServer | Role::PowerUser | Role::User
            ),
        },
        Scope::Project { .. } => match kind {
            RecordClass::Space => false,
            RecordClass::Project => change == Change::Update && grant.role == Role::Admin,
            RecordClass::Dataset if change == Change::Update => {
                matches!(grant.role, Role::Admin | Role::PowerUser)
            }
            _ => matches!(grant.role, Role::Admin | Role::PowerUser | Role::User),
        },
    }
}

/// Each eligible role must also match the target scope. A powerful role in a
/// different space cannot augment a weaker role on this record. Space creation
/// is the native exception: it creates a new scope and may grant its creator
/// administration there; the adapter must persist that native grant atomically.
pub fn authorize_change(
    context: &AccessContext,
    kind: RecordClass,
    change: Change,
    resource: &Resource,
    now: i64,
) -> Result<(), Denial> {
    if !context.identity.valid_at(now) {
        return Err(Denial::Unauthenticated);
    }
    if (change == Change::Restore && matches!(kind, RecordClass::Space | RecordClass::Project))
        || (matches!(change, Change::Archive | Change::Unarchive) && kind != RecordClass::Dataset)
    {
        return Err(Denial::Forbidden);
    }
    if resource.is_internal {
        return Err(Denial::Forbidden);
    }
    for grant in &context.grants {
        if !threshold(grant, kind, change) {
            continue;
        }
        if kind == RecordClass::Space && change == Change::Create {
            return Ok(());
        }
        let single = AccessContext {
            identity: context.identity.clone(),
            grants: vec![grant.clone()],
            project_authorization: context.project_authorization,
        };
        if authorize(&single, Action::Write, resource, now).is_ok() {
            return Ok(());
        }
    }
    Err(Denial::Forbidden)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidCode;
impl std::fmt::Display for InvalidCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Invalid native record code")
    }
}
impl std::error::Error for InvalidCode {}

/// Bundled native identifier grammar and schema-213 CODE length. Do not trim,
/// substitute punctuation or apply locale-sensitive Unicode case conversion.
pub fn normalize_code(code: &str) -> Result<String, InvalidCode> {
    if code.is_empty()
        || code.len() > 256
        || !code
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
    {
        return Err(InvalidCode);
    }
    Ok(code.to_ascii_uppercase())
}
