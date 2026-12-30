//! Stage verified AFS effects for one explicitly selected storage participant.
//! This trusted adapter does not authorize an owner or publish files. Callers must
//! recheck native access/lifecycle under retained database locks, then submit the
//! returned trees and changes through a coordinated mutation.
mod directory;
mod selection;
pub mod snapshots;
use crate::storage_participant::{
    StagedContent, StorageChange, StorageError, StorageParticipant, StorageTree,
    manifest::Kind as StorageKind,
};
use openmis_compatibility::openbis_7_0::afs::operations::{
    Command, Inventory, Limits, Observation, Place, Plan, Step,
};
use openmis_domain::files::{Error as RuleError, Kind, LogicalPath};
pub use selection::OwnerTree;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfsError {
    Rule(RuleError),
    Storage(StorageError),
}
impl std::fmt::Display for AfsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "AFS staging: {self:?}")
    }
}
impl std::error::Error for AfsError {}
impl From<RuleError> for AfsError {
    fn from(error: RuleError) -> Self {
        Self::Rule(error)
    }
}
impl From<StorageError> for AfsError {
    fn from(error: StorageError) -> Self {
        Self::Storage(error)
    }
}
pub struct PlannedAfs {
    pub trees: Vec<StorageTree>,
    pub changes: Vec<StorageChange>,
}
fn physical(owners: &BTreeMap<String, OwnerTree>, place: &Place) -> Result<String, AfsError> {
    let tree = owners.get(&place.owner).ok_or(RuleError::InvalidOwner)?;
    Ok(if place.path.is_root() {
        tree.owner_root.clone()
    } else {
        format!("{}{}", tree.owner_root, place.path.as_str())
    })
}
/// Copy bytes before opening publication transactions. No OS roots, paths from a
/// request, or configured resources are inferred from the current directory.
pub async fn stage(
    participant: &StorageParticipant,
    owners: BTreeMap<String, StorageTree>,
    command: Command,
    limits: Limits,
    local_time: impl Fn(i64) -> Result<String, RuleError> + Send,
    replacement: Option<StagedContent>,
) -> Result<PlannedAfs, AfsError> {
    let selected = owners
        .into_iter()
        .map(|(id, tree)| Ok((id, OwnerTree::existing(tree)?)))
        .collect::<Result<BTreeMap<_, _>, AfsError>>()?;
    stage_selected(
        participant,
        selected,
        command,
        limits,
        local_time,
        replacement,
    )
    .await
}
/// Stages an initial owner hierarchy together with the requested operation. The
/// native registration must use these same observed locations at admission.
pub async fn stage_selected(
    participant: &StorageParticipant,
    owners: BTreeMap<String, OwnerTree>,
    command: Command,
    limits: Limits,
    local_time: impl Fn(i64) -> Result<String, RuleError> + Send,
    replacement: Option<StagedContent>,
) -> Result<PlannedAfs, AfsError> {
    let directory = match &command {
        Command::CreateDirectory { target } => Some(physical(&owners, target)?),
        Command::Copy { source, target } => {
            let path = physical(&owners, source)?;
            owners
                .get(&source.owner)
                .and_then(|o| o.tree.entries().get(&path))
                .filter(|v| v.is_directory())
                .map(|_| physical(&owners, target))
                .transpose()?
        }
        _ => None,
    };
    let mut plan = stage_commands(
        participant,
        owners,
        vec![command],
        limits,
        local_time,
        replacement,
    )
    .await?;
    if let Some(path) = directory {
        directory::complete(participant, &path, &mut plan, limits).await?;
    }
    Ok(plan)
}
async fn stage_commands(
    participant: &StorageParticipant,
    owners: BTreeMap<String, OwnerTree>,
    commands: Vec<Command>,
    limits: Limits,
    local_time: impl Fn(i64) -> Result<String, RuleError> + Send,
    replacement: Option<StagedContent>,
) -> Result<PlannedAfs, AfsError> {
    let files = if let Some(content) = replacement {
        let [Command::Replace { source }] = commands.as_slice() else {
            return Err(RuleError::InvalidVersion.into());
        };
        BTreeMap::from([(source.clone(), content)])
    } else {
        BTreeMap::new()
    };
    stage_inputs(participant, owners, commands, limits, local_time, files).await
}
/// New files form one ordered plan, including implicit parent directories and
/// native cache invalidations. Every target requires exactly one staged input.
pub async fn stage_uploads(
    participant: &StorageParticipant,
    owners: BTreeMap<String, OwnerTree>,
    files: BTreeMap<Place, StagedContent>,
    limits: Limits,
    local_time: impl Fn(i64) -> Result<String, RuleError> + Send,
) -> Result<PlannedAfs, AfsError> {
    if files.is_empty() || files.len() > limits.max_steps {
        return Err(RuleError::Capacity.into());
    }
    let commands = files
        .keys()
        .cloned()
        .map(|target| Command::CreateFile { target })
        .collect();
    stage_inputs(participant, owners, commands, limits, local_time, files).await
}
async fn stage_inputs(
    participant: &StorageParticipant,
    owners: BTreeMap<String, OwnerTree>,
    commands: Vec<Command>,
    limits: Limits,
    local_time: impl Fn(i64) -> Result<String, RuleError> + Send,
    mut files: BTreeMap<Place, StagedContent>,
) -> Result<PlannedAfs, AfsError> {
    let mut inventory = Inventory::new();
    for (owner, tree) in &owners {
        if tree
            .resource
            .as_deref()
            .is_some_and(|r| r != participant.resource())
        {
            return Err(RuleError::InvalidOwner.into());
        }
        if owners
            .iter()
            .any(|(other, t)| other != owner && t.owner_root == tree.owner_root)
        {
            return Err(RuleError::InvalidOwner.into());
        }
        if tree.tree.entries().is_empty() {
            inventory.insert(
                Place {
                    owner: owner.clone(),
                    path: LogicalPath::parse("/")?,
                },
                Observation {
                    kind: Kind::Directory,
                    version: None,
                    modified_unix_millis: None,
                },
            );
        }
        for (path, version) in tree.tree.entries() {
            let suffix = path
                .strip_prefix(&tree.owner_root)
                .ok_or(RuleError::InvalidPath)?;
            let logical = LogicalPath::parse(if suffix.is_empty() { "/" } else { suffix })?;
            let kind = match version.kind {
                StorageKind::File => Kind::File,
                StorageKind::Directory => Kind::Directory,
            };
            let modified_unix_millis = tree.tree.modified_unix_millis(path);
            inventory.insert(
                Place {
                    owner: owner.clone(),
                    path: logical,
                },
                Observation {
                    kind,
                    version: Some(version.clone()),
                    modified_unix_millis,
                },
            );
        }
    }
    let plan = Plan::build_many(inventory, commands, limits, local_time)?;
    let writes: Vec<_> = plan
        .steps()
        .iter()
        .filter_map(|s| match s {
            Step::Replace { target, .. } | Step::CreateFile { target } => Some(target),
            _ => None,
        })
        .collect();
    if writes.len() != files.len()
        || writes
            .iter()
            .copied()
            .collect::<std::collections::BTreeSet<_>>()
            != files.keys().collect()
    {
        return Err(RuleError::InvalidVersion.into());
    }
    let touched: std::collections::BTreeSet<_> = plan
        .steps()
        .iter()
        .map(|step| match step {
            Step::MakeDirectory { target }
            | Step::CreateFile { target }
            | Step::Copy { target, .. }
            | Step::Move { target, .. }
            | Step::Remove { target, .. }
            | Step::Replace { target, .. } => &target.owner,
        })
        .collect();
    let mut directories = std::collections::BTreeSet::new();
    let mut changes = Vec::new();
    for owner in touched {
        let selection = owners.get(owner).ok_or(RuleError::InvalidOwner)?;
        for path in selection.bootstrap() {
            if directories.insert(path.clone()) {
                changes.push(StorageChange::MakeDirectory { path });
            }
        }
    }
    if changes.len() + plan.steps().len() > limits.max_steps {
        return Err(RuleError::Capacity.into());
    }
    for step in plan.into_steps() {
        let change = match step {
            Step::CreateFile { target } => StorageChange::Put {
                path: physical(&owners, &target)?,
                expected: None,
                content: files.remove(&target).ok_or(RuleError::InvalidVersion)?,
            },
            Step::MakeDirectory { target } => StorageChange::MakeDirectory {
                path: physical(&owners, &target)?,
            },
            Step::Replace { target, expected } => StorageChange::Put {
                path: physical(&owners, &target)?,
                expected: Some(expected.ok_or(RuleError::InvalidVersion)?),
                content: files.remove(&target).ok_or(RuleError::InvalidVersion)?,
            },
            Step::Copy {
                source,
                target,
                expected,
            } => {
                let expected = expected.ok_or(RuleError::InvalidVersion)?;
                let path = physical(&owners, &source)?;
                // Every copy must have an original committed preimage; copying
                // newly generated content in a later step needs a separate plan.
                if owners
                    .get(&source.owner)
                    .and_then(|t| t.tree.entries().get(&path))
                    != Some(&expected)
                {
                    return Err(RuleError::Unsupported.into());
                }
                let image = participant.stage_copy(&path, &expected).await?;
                StorageChange::Put {
                    path: physical(&owners, &target)?,
                    expected: None,
                    content: image,
                }
            }
            Step::Move {
                source,
                target,
                expected,
            } => StorageChange::Move {
                source: physical(&owners, &source)?,
                target: physical(&owners, &target)?,
                expected: expected.ok_or(RuleError::InvalidVersion)?,
            },
            Step::Remove {
                target,
                expected,
                empty_only,
            } => {
                let expected = expected.ok_or(RuleError::InvalidVersion)?;
                let path = physical(&owners, &target)?;
                if empty_only {
                    StorageChange::RemoveEmptyDirectory { path, expected }
                } else {
                    StorageChange::Remove { path, expected }
                }
            }
        };
        changes.push(change);
    }
    let trees: BTreeMap<_, _> = owners
        .into_values()
        .map(|selection| (selection.tree.root().to_owned(), selection.tree))
        .collect();
    Ok(PlannedAfs {
        trees: trees.into_values().collect(),
        changes,
    })
}
