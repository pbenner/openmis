//! Administration form values stay typed and preserve untouched native metadata.
use openmis_contracts::{
    dto,
    values::{Nullable, Presence},
};

#[derive(Clone)]
pub struct IdentityEdit {
    pub original: dto::Identity,
    pub display_name: String,
    pub active: bool,
    pub email: String,
    pub email_changed: bool,
}
impl IdentityEdit {
    pub fn new(original: dto::Identity) -> Self {
        let email = match &original.email {
            Presence::Present(Nullable::Value(value)) => value.clone(),
            _ => String::new(),
        };
        Self {
            display_name: original.display_name.clone(),
            active: original.active,
            original,
            email,
            email_changed: false,
        }
    }
    pub fn patch(&self) -> Result<dto::UpdateIdentityRequest, &'static str> {
        if self.display_name.trim().is_empty() {
            return Err("Enter a display name.");
        }
        Ok(dto::UpdateIdentityRequest {
            display_name: if self.display_name != self.original.display_name {
                Presence::Present(self.display_name.clone())
            } else {
                Presence::Missing
            },
            active: if self.active != self.original.active {
                Presence::Present(self.active)
            } else {
                Presence::Missing
            },
            email: if !self.email_changed {
                Presence::Missing
            } else {
                Presence::Present(if self.email.is_empty() {
                    Nullable::Null
                } else {
                    Nullable::Value(self.email.clone())
                })
            },
        })
    }
}

pub fn scope_name(scope: &dto::AccessScope) -> String {
    match scope {
        dto::AccessScope::Instance {} => "Entire installation".into(),
        dto::AccessScope::Space { entity_id } => format!("Space {}", entity_id.0),
        dto::AccessScope::Project { entity_id } => format!("Project {}", entity_id.0),
    }
}
pub fn grant_request(
    subject: dto::Subject,
    role: &dto::RoleDefinition,
    kind: &str,
    destination: &str,
) -> Result<dto::CreateGrantRequest, &'static str> {
    if subject.id.0.is_empty() {
        return Err("Choose an identity or group.");
    }
    let (supported, scope) = match kind {
        "instance" => (
            dto::RoleDefinitionSupportedScopesItem::Instance,
            dto::AccessScope::Instance {},
        ),
        "space" if !destination.is_empty() => (
            dto::RoleDefinitionSupportedScopesItem::Space,
            dto::AccessScope::Space {
                entity_id: dto::Id(destination.into()),
            },
        ),
        "project" if !destination.is_empty() => (
            dto::RoleDefinitionSupportedScopesItem::Project,
            dto::AccessScope::Project {
                entity_id: dto::Id(destination.into()),
            },
        ),
        _ => return Err("Choose an explicit scope and its space or project."),
    };
    if !role.supported_scopes.contains(&supported) {
        return Err("This role does not support the selected scope.");
    }
    Ok(dto::CreateGrantRequest {
        subject,
        role: role.code.clone(),
        scope,
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Identities,
    Groups,
    Memberships,
    Roles,
    Grants,
}
impl Section {
    pub fn label(self) -> &'static str {
        match self {
            Self::Identities => "Identities",
            Self::Groups => "Groups",
            Self::Memberships => "Memberships",
            Self::Roles => "Roles",
            Self::Grants => "Grants",
        }
    }
    pub fn operation(self) -> &'static str {
        match self {
            Self::Identities => "list_identities",
            Self::Groups => "list_groups",
            Self::Memberships => "list_memberships",
            Self::Roles => "list_roles",
            Self::Grants => "list_grants",
        }
    }
}
#[derive(Clone)]
pub enum Entry {
    Identity(dto::Identity),
    Group(dto::Group),
    Membership(dto::Membership),
    Role(dto::RoleDefinition),
    Grant(dto::Grant),
}
impl Entry {
    pub fn matches_deletion(&self, result: &dto::DeletionResult) -> bool {
        let (kind, id) = match self {
            Self::Identity(value) => ("identity", &value.id),
            Self::Group(value) => ("group", &value.id),
            Self::Membership(value) => ("membership", &value.id),
            Self::Grant(value) => ("grant", &value.id),
            Self::Role(_) => return false,
        };
        result.purged && result.target_type == kind && &result.target_id == id
    }
    pub fn label(&self) -> String {
        match self {
            Self::Identity(v) => format!(
                "{} · {}{}",
                v.display_name,
                v.user_name,
                if v.active { "" } else { " · inactive" }
            ),
            Self::Group(v) => v.code.clone(),
            Self::Membership(v) => format!("Identity {} in {}", v.identity_id.0, v.group_id.0),
            Self::Role(v) => v.code.clone(),
            Self::Grant(v) => format!(
                "{} · {} · {} {}",
                v.role,
                scope_name(&v.scope),
                match v.subject.kind {
                    dto::SubjectKind::Identity => "Identity",
                    dto::SubjectKind::Group => "Group",
                },
                v.subject.id.0
            ),
        }
    }
}
#[derive(Clone)]
pub struct Directory {
    pub items: Vec<Entry>,
    pub page: dto::PageInfo,
}
