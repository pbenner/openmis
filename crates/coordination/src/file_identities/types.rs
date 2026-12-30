use super::*;
use openmis_domain::files::LogicalPath;

pub struct FileObservation {
    pub owner: OwnerRef,
    pub resource: String,
    pub logical_path: String,
    pub object: crate::storage_participant::ObjectIdentity,
}

/// Private locator, never an authorization grant. Resolve it only through current
/// native owner access and verify the actual object's key before disclosure.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileBinding {
    pub id: String,
    pub owner: OwnerRef,
    pub resource: String,
    pub logical_path: String,
    pub object_key: String,
}
impl FileBinding {
    pub(super) fn validate(&self) -> Result<(), ManagementError> {
        if self.id.is_empty()
            || self.id.len() > 512
            || self.id.chars().any(char::is_control)
            || !matches!(self.owner.kind.as_str(), "objects" | "collections")
            || self.owner.id.is_empty()
            || self.owner.id.len() > 512
            || self.owner.id.chars().any(char::is_control)
            || self.resource.is_empty()
            || self.resource.len() > 128
            || !self
                .resource
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.'))
            || self.object_key.len() != 64
            || !self
                .object_key
                .bytes()
                .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
        {
            return Err(ManagementError::Invalid);
        }
        LogicalPath::parse(&self.logical_path).map_err(|_| ManagementError::Invalid)?;
        Ok(())
    }
}
/// Exact before/after state sealed by a worker while native permissions and
/// storage preconditions are locked. None denotes creation or retirement.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BindingChange {
    pub before: Option<FileBinding>,
    pub after: Option<FileBinding>,
}
impl BindingChange {
    pub(super) fn id(&self) -> Result<&str, ManagementError> {
        let binding = self
            .after
            .as_ref()
            .or(self.before.as_ref())
            .ok_or(ManagementError::Invalid)?;
        for value in self.before.iter().chain(self.after.iter()) {
            value.validate()?;
            if value.id != binding.id {
                return Err(ManagementError::Invalid);
            }
        }
        Ok(&binding.id)
    }
}
pub(super) fn validate(changes: &[BindingChange]) -> Result<(), ManagementError> {
    if changes.is_empty() || changes.len() > 256 {
        return Err(ManagementError::Capacity);
    }
    let mut ids = std::collections::BTreeSet::new();
    let mut keys = std::collections::BTreeSet::new();
    for change in changes {
        if !ids.insert(change.id()?) {
            return Err(ManagementError::Invalid);
        }
        if let Some(after) = &change.after
            && !keys.insert((&after.resource, &after.object_key))
        {
            return Err(ManagementError::Invalid);
        }
    }
    Ok(())
}
