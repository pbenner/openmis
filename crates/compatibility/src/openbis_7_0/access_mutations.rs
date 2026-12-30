//! Access administration in coordinator-owned native transactions. Validation
//! locks the canonical directory; application follows durable intent and never
//! commits. External account provisioning/binding belongs to the trusted caller.
mod apply;
mod query;
mod validation;
use super::{
    access::AccessDirectory,
    mutations::{MutationError, identifiers::SequencePreview, transaction::TransactionSeal},
};
use openmis_domain::authorization::{AccessContext, Resource, Role};
pub use query::get_in;
use serde::{Deserialize, Serialize};
use serde_json::Value;
pub use validation::authorize_in;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AccessKind {
    Identity,
    Group,
    Membership,
    Grant,
}
impl AccessKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Identity => "identity",
            Self::Group => "group",
            Self::Membership => "membership",
            Self::Grant => "grant",
        }
    }
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AccessRecord {
    pub kind: AccessKind,
    pub id: String,
    pub revision: String,
    pub value: Value,
}
#[derive(Debug, Clone)]
pub enum AccessSubject {
    Identity(String),
    Group(String),
}
/// Organization identifiers are native public IDs (space code/project perm ID),
/// never caller-supplied SQL technical keys.
#[derive(Debug, Clone)]
pub enum AccessScope {
    Instance,
    Space(String),
    Project(String),
}
#[derive(Debug, Clone)]
pub enum AccessCommand {
    /// The caller must establish the configured external subject binding before
    /// submitting this native plan. This does not create authentication credentials.
    CreateIdentity {
        user_name: String,
        display_name: String,
        email: Option<String>,
    },
    UpdateIdentity {
        id: String,
        display_name: Option<String>,
        active: Option<bool>,
        email: Option<Option<String>>,
        expected_revision: String,
    },
    CreateGroup {
        code: String,
        description: Option<String>,
    },
    UpdateGroup {
        id: String,
        description: String,
        expected_revision: String,
    },
    CreateMembership {
        group_id: String,
        identity_id: String,
    },
    CreateGrant {
        subject: AccessSubject,
        role: Role,
        scope: AccessScope,
    },
    Delete {
        kind: AccessKind,
        id: String,
        expected_revision: String,
    },
}
impl AccessCommand {
    pub fn kind(&self) -> AccessKind {
        match self {
            Self::CreateIdentity { .. } | Self::UpdateIdentity { .. } => AccessKind::Identity,
            Self::CreateGroup { .. } | Self::UpdateGroup { .. } => AccessKind::Group,
            Self::CreateMembership { .. } => AccessKind::Membership,
            Self::CreateGrant { .. } => AccessKind::Grant,
            Self::Delete { kind, .. } => *kind,
        }
    }
    fn existing(&self) -> Option<(&str, &str)> {
        match self {
            Self::UpdateIdentity {
                id,
                expected_revision,
                ..
            }
            | Self::UpdateGroup {
                id,
                expected_revision,
                ..
            }
            | Self::Delete {
                id,
                expected_revision,
                ..
            } => Some((id, expected_revision)),
            _ => None,
        }
    }
}
pub struct AccessWriter {
    access: AccessDirectory,
}
impl AccessWriter {
    pub fn new(access: AccessDirectory) -> Self {
        Self { access }
    }
}

pub struct PlannedAccess {
    command: AccessCommand,
    actor: String,
    actor_key: i64,
    actor_before: AccessContext,
    actor_after: Option<AccessContext>,
    directory: AccessDirectory,
    id: String,
    key: Option<i64>,
    person: Option<i64>,
    group: Option<i64>,
    space: Option<i64>,
    project: Option<i64>,
    event: Option<i64>,
    before: Option<AccessRecord>,
    after: Option<AccessRecord>,
    sequences: Vec<SequencePreview>,
    allocated: Vec<String>,
    scopes: Vec<String>,
    seal: TransactionSeal,
    applied: bool,
}
impl PlannedAccess {
    pub fn kind(&self) -> AccessKind {
        self.command.kind()
    }
    pub fn id(&self) -> &str {
        &self.id
    }
    pub fn record(&self) -> Option<&AccessRecord> {
        self.after.as_ref()
    }
    pub fn allocated_ids(&self) -> &[String] {
        &self.allocated
    }
    pub fn publication_scopes(&self) -> &[String] {
        &self.scopes
    }
    pub fn authorization_scope(&self) -> Resource {
        resource(self.space, self.project)
    }
}
fn key(id: &str) -> Result<i64, MutationError> {
    let value = id
        .parse::<i64>()
        .ok()
        .filter(|v| *v > 0)
        .ok_or(MutationError::Invalid)?;
    if value.to_string() != id {
        return Err(MutationError::Invalid);
    }
    Ok(value)
}
pub fn role_code(role: Role) -> &'static str {
    match role {
        Role::Disabled => "DISABLED",
        Role::Admin => "ADMIN",
        Role::User => "USER",
        Role::PowerUser => "POWER_USER",
        Role::Observer => "OBSERVER",
        Role::EtlServer => "ETL_SERVER",
    }
}
pub fn parse_role(code: &str) -> Result<Role, MutationError> {
    match code {
        "DISABLED" => Ok(Role::Disabled),
        "ADMIN" => Ok(Role::Admin),
        "USER" => Ok(Role::User),
        "POWER_USER" => Ok(Role::PowerUser),
        "OBSERVER" => Ok(Role::Observer),
        "ETL_SERVER" => Ok(Role::EtlServer),
        _ => Err(MutationError::Invalid),
    }
}
fn same_context(left: &Option<AccessContext>, right: &Option<AccessContext>) -> bool {
    match (left, right) {
        (None, None) => true,
        (Some(a), Some(b)) => {
            a.identity == b.identity
                && a.project_authorization == b.project_authorization
                && a.grants.len() == b.grants.len()
                && a.grants.iter().all(|g| b.grants.contains(g))
        }
        _ => false,
    }
}
fn resource(space: Option<i64>, project: Option<i64>) -> Resource {
    Resource {
        space_id: space.map(|v| v.to_string()),
        project_id: project.map(|v| v.to_string()),
        is_internal: false,
    }
}
