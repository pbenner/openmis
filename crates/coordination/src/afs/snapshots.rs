//! Captures native snapshot copies before publication. References remain private
//! control-store data; resolution requires a fresh authorized owner inventory.
use super::*;
use crate::{publication::FileSelection, storage_participant::StorageVersion};
use openmis_compatibility::openbis_7_0::afs::{Area, classify};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Reference {
    format: String,
    resource: String,
    owner_root: String,
    version: StorageVersion,
}
pub struct Capture {
    pub logical_path: LogicalPath,
    reference: Reference,
}
impl Capture {
    pub fn size_bytes(&self) -> u64 {
        self.reference.version.size
    }
    pub fn version(&self) -> Result<String, AfsError> {
        Ok(format!(
            "{:x}",
            Sha256::digest(self.storage_reference()?.as_bytes())
        ))
    }
    /// Internal manifest only; never put this value in a public DTO or URL.
    pub fn storage_reference(&self) -> Result<String, AfsError> {
        serde_json::to_string(&self.reference).map_err(|_| RuleError::InvalidVersion.into())
    }
}
pub struct GroupCapture {
    pub publication: PlannedAfs,
    pub entries: Vec<Capture>,
}
pub async fn capture(
    participant: &StorageParticipant,
    owner: String,
    selection: OwnerTree,
    paths: Vec<LogicalPath>,
    at_unix_millis: i64,
    limits: Limits,
    local_time: impl Fn(i64) -> Result<String, RuleError> + Send,
) -> Result<GroupCapture, AfsError> {
    if paths.len() > limits.max_entries || paths.len() > limits.max_steps {
        return Err(RuleError::Capacity.into());
    }
    let selected: BTreeSet<_> = paths.iter().cloned().collect();
    if selected.len() != paths.len() {
        return Err(RuleError::Duplicate.into());
    }
    let root = selection.location().to_owned();
    let commands = paths
        .into_iter()
        .map(|path| Command::Snapshot {
            source: Place {
                owner: owner.clone(),
                path,
            },
            at_unix_millis,
        })
        .collect();
    let publication = stage_commands(
        participant,
        BTreeMap::from([(owner, selection)]),
        commands,
        limits,
        local_time,
        None,
    )
    .await?;
    let mut entries = Vec::new();
    for change in &publication.changes {
        if let StorageChange::Put {
            path,
            expected: None,
            content,
        } = change
        {
            let logical =
                LogicalPath::parse(path.strip_prefix(&root).ok_or(RuleError::InvalidPath)?)?;
            let Area::Snapshot { source, .. } = classify(&logical)? else {
                return Err(RuleError::InvalidVersion.into());
            };
            if !selected.contains(&source) || content.0.version.kind != StorageKind::File {
                return Err(RuleError::InvalidVersion.into());
            }
            entries.push(Capture {
                logical_path: source,
                reference: Reference {
                    format: "openmis.afs-snapshot/1".into(),
                    resource: participant.resource().into(),
                    owner_root: root.clone(),
                    version: content.0.version.clone(),
                },
            });
        }
    }
    if entries.len() != selected.len() {
        return Err(RuleError::InvalidVersion.into());
    }
    entries.sort_by(|a, b| a.logical_path.cmp(&b.logical_path));
    Ok(GroupCapture {
        publication,
        entries,
    })
}

/// Find the exact retained object, including after an in-owner rename or trash
/// operation. A copy, replacement, missing version or different owner root is
/// unavailable; matching current file bytes are never substituted. The caller
/// still authorizes the owner and uses a publication-checked pinned download.
pub fn resolve(
    stored_reference: &str,
    expected_version: &str,
    resource: &str,
    owner_root: &str,
    inventory: &StorageTree,
) -> Result<Option<FileSelection>, AfsError> {
    resolve_inner(
        stored_reference,
        expected_version,
        resource,
        owner_root,
        inventory,
        false,
    )
}
/// Locate a retained object in a metadata-only inventory. The returned full
/// captured version MUST be verified by pin_version before returning any bytes.
pub fn locate_for_download(
    stored_reference: &str,
    expected_version: &str,
    resource: &str,
    owner_root: &str,
    inventory: &StorageTree,
) -> Result<Option<FileSelection>, AfsError> {
    resolve_inner(
        stored_reference,
        expected_version,
        resource,
        owner_root,
        inventory,
        true,
    )
}
fn resolve_inner(
    stored_reference: &str,
    expected_version: &str,
    resource: &str,
    owner_root: &str,
    inventory: &StorageTree,
    metadata_only: bool,
) -> Result<Option<FileSelection>, AfsError> {
    if stored_reference.len() > 8192 {
        return Err(RuleError::Capacity.into());
    }
    if format!("{:x}", Sha256::digest(stored_reference.as_bytes())) != expected_version {
        return Err(RuleError::InvalidVersion.into());
    }
    let reference: Reference =
        serde_json::from_str(stored_reference).map_err(|_| RuleError::InvalidVersion)?;
    if reference.format != "openmis.afs-snapshot/1"
        || reference.version.kind != StorageKind::File
        || reference.version.digest.is_none()
    {
        return Err(RuleError::InvalidVersion.into());
    }
    if reference.resource != resource
        || reference.owner_root != owner_root
        || inventory.root() != owner_root
    {
        return Ok(None);
    }
    let mut found = None;
    for (path, version) in inventory.entries() {
        if if metadata_only {
            version.metadata() != reference.version.metadata()
        } else {
            version != &reference.version
        } {
            continue;
        }
        let logical = LogicalPath::parse(
            path.strip_prefix(owner_root)
                .ok_or(RuleError::InvalidPath)?,
        )?;
        if !matches!(classify(&logical)?, Area::Snapshot { .. }) {
            continue;
        }
        if found.is_some() {
            return Err(RuleError::Duplicate.into());
        }
        found = Some(FileSelection {
            path: path.clone(),
            version: reference.version.clone(),
        });
    }
    Ok(found)
}
