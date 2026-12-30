use super::*;
use openmis_domain::{
    entities::{Modification, mutations::RecordClass},
    files::{LogicalPath, Owner, Version},
    snapshots::{Limits, Snapshot, SnapshotEntry},
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OwnerRef {
    pub kind: String,
    pub id: String,
}
impl OwnerRef {
    pub(super) fn domain(&self) -> Result<Owner, ManagementError> {
        let kind = match self.kind.as_str() {
            "objects" => RecordClass::Object,
            "collections" => RecordClass::Collection,
            _ => return Err(ManagementError::Invalid),
        };
        let owner = Owner {
            kind,
            id: self.id.clone(),
        };
        owner.validate().map_err(|_| ManagementError::Invalid)?;
        Ok(owner)
    }
    pub fn scope(&self) -> String {
        format!("afs-owner:{}:{}:{}", self.kind, self.id.len(), self.id)
    }
}
pub(super) fn identity(id: &str) -> Result<(), ManagementError> {
    if id.is_empty() || id.len() > 512 || id.chars().any(char::is_control) {
        Err(ManagementError::Invalid)
    } else {
        Ok(())
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnnotationContent {
    pub description: String,
    pub metadata: Value,
}
impl AnnotationContent {
    pub fn validate(&self) -> Result<(), ManagementError> {
        if self.description.contains('\0') || !self.metadata.is_object() {
            return Err(ManagementError::Invalid);
        }
        if self.description.len() > 65536 || self.metadata.to_string().len() > 65536 {
            return Err(ManagementError::Capacity);
        }
        // PostgreSQL JSONB cannot represent NUL in either keys or strings. Reject
        // it as invalid input, including nested values, before any intent write.
        let mut pending = vec![&self.metadata];
        while let Some(value) = pending.pop() {
            match value {
                Value::String(s) if s.contains('\0') => return Err(ManagementError::Invalid),
                Value::Array(values) => pending.extend(values),
                Value::Object(fields) => {
                    if fields.keys().any(|key| key.contains('\0')) {
                        return Err(ManagementError::Invalid);
                    }
                    pending.extend(fields.values());
                }
                _ => {}
            }
        }
        Ok(())
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnnotationUpdate {
    pub owner: OwnerRef,
    pub file_id: String,
    pub previous_revision: Option<String>,
    pub content: AnnotationContent,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SnapshotFile {
    pub logical_path: String,
    pub file_id: String,
    pub version: String,
    pub size_bytes: u64,
    pub storage_reference: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SnapshotManifest {
    pub id: String,
    pub owner: OwnerRef,
    pub label: String,
    pub entries: Vec<SnapshotFile>,
}
impl SnapshotManifest {
    /// Validates captured immutable versions; does not capture content or certify
    /// availability. Storage references are internal adapter inputs, not DTOs.
    pub fn validate(&self) -> Result<(), ManagementError> {
        if self.entries.len() > 16384
            || serde_json::to_vec(self)
                .map_err(|_| ManagementError::Invalid)?
                .len()
                > 8 * 1024 * 1024
        {
            return Err(ManagementError::Capacity);
        }
        let owner = self.owner.domain()?;
        let entries = self
            .entries
            .iter()
            .map(|e| {
                Ok(SnapshotEntry {
                    owner: owner.clone(),
                    logical_path: LogicalPath::parse(&e.logical_path)
                        .map_err(|_| ManagementError::Invalid)?,
                    file_id: e.file_id.clone(),
                    version: Version {
                        token: e.version.clone(),
                        storage_reference: e.storage_reference.clone(),
                        size_bytes: Some(e.size_bytes),
                    },
                })
            })
            .collect::<Result<Vec<_>, ManagementError>>()?;
        Snapshot::new(
            self.id.clone(),
            owner,
            self.label.clone(),
            Modification {
                actor_id: None,
                at_unix_micros: None,
            },
            entries,
            Limits {
                max_entries: 16384,
                max_manifest_bytes: 8 * 1024 * 1024,
            },
        )
        .map_err(|e| {
            if e == openmis_domain::files::Error::Capacity {
                ManagementError::Capacity
            } else {
                ManagementError::Invalid
            }
        })?;
        Ok(())
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum ExtensionEffect {
    Annotation(AnnotationUpdate),
    Snapshot(SnapshotManifest),
    DeleteSnapshot(SnapshotDeletion),
}
impl ExtensionEffect {
    pub fn owner(&self) -> &OwnerRef {
        match self {
            Self::Annotation(a) => &a.owner,
            Self::Snapshot(s) => &s.owner,
            Self::DeleteSnapshot(s) => &s.owner,
        }
    }
    pub fn id(&self) -> &str {
        match self {
            Self::Annotation(a) => &a.file_id,
            Self::Snapshot(s) => &s.id,
            Self::DeleteSnapshot(s) => &s.id,
        }
    }
    pub fn target(&self) -> String {
        match self {
            Self::Annotation(a) => format!("entity-file:{}", a.file_id),
            Self::Snapshot(s) => s.owner.scope(),
            Self::DeleteSnapshot(s) => format!("snapshot:{}", s.id),
        }
    }
    pub(super) fn validate(&self) -> Result<(), ManagementError> {
        self.owner().domain()?;
        match self {
            Self::Annotation(a) => {
                identity(&a.file_id)?;
                if let Some(r) = &a.previous_revision {
                    identity(r)?;
                }
                a.content.validate()
            }
            Self::Snapshot(s) => s.validate(),
            Self::DeleteSnapshot(s) => {
                identity(&s.id)?;
                identity(&s.expected_revision)
            }
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExtensionIntent {
    pub effect: ExtensionEffect,
    pub result_body: String,
    pub result_identity: Value,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileAnnotation {
    pub owner: OwnerRef,
    pub file_id: String,
    pub revision: String,
    pub content: AnnotationContent,
    pub actor_id: String,
    pub at: String,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileSnapshot {
    pub manifest: SnapshotManifest,
    pub revision: String,
    pub actor_id: String,
    pub at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SnapshotDeletion {
    pub id: String,
    pub owner: OwnerRef,
    pub expected_revision: String,
}
