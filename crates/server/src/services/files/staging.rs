//! Logical command staging. Request data cannot choose a physical location or
//! participant. Native write locks, revision preconditions and publication remain
//! mandatory at admission; this phase creates only private staged bytes.
use super::{AfsCatalog, AfsReadServices, OwnerSelection};
use openmis_compatibility::openbis_7_0::{
    access::AccessDirectory,
    afs::{
        AfsAccess,
        operations::{Command, Limits, Place},
    },
    storage::StorageError,
};
use openmis_coordination::{
    afs::{AfsError, OwnerTree, PlannedAfs, stage_selected},
    coordinator::CoordinatorError,
    storage_participant::{StagedContent, StorageParticipant},
};
use openmis_domain::{
    entities::mutations::{Change, authorize_change},
    files::{Error, LogicalPath, Owner},
};
use std::{collections::BTreeMap, sync::Arc};

#[derive(Clone, Copy)]
pub struct AfsStagingSettings {
    pub plan: Limits,
    pub max_inventory_bytes: usize,
    pub max_concurrent: usize,
}
pub struct StagedAfsCommand {
    pub owners: Vec<OwnerSelection>,
    pub resource: String,
    pub publication: PlannedAfs,
    pub observations: BTreeMap<String, StagingObservation>,
    pub captures: Vec<openmis_coordination::afs::snapshots::Capture>,
}
pub struct StagingObservation {
    pub native_revision: String,
    pub files_revision: String,
}
pub struct AfsStager {
    reads: Arc<AfsReadServices>,
    catalog: Arc<AfsCatalog>,
    access: AccessDirectory,
    participants: BTreeMap<String, StorageParticipant>,
    settings: AfsStagingSettings,
    budget: tokio::sync::Semaphore,
}
enum StagingInput {
    Command {
        command: Command,
        replacement: Option<StagedContent>,
    },
    Uploads(BTreeMap<Place, StagedContent>),
    Metadata(String),
    Snapshot {
        owner: String,
        paths: Vec<LogicalPath>,
        at: i64,
    },
}
impl AfsStager {
    pub async fn stage_metadata(
        &self,
        actor: &str,
        now: i64,
        owner: Owner,
    ) -> Result<StagedAfsCommand, CoordinatorError> {
        self.stage_inner(
            actor,
            now,
            BTreeMap::from([(owner.id.clone(), owner.clone())]),
            StagingInput::Metadata(owner.id),
            |_| Err(Error::Unsupported),
        )
        .await
    }
    pub async fn stage_snapshot(
        &self,
        actor: &str,
        now: i64,
        owner: Owner,
        paths: Vec<LogicalPath>,
        local_time: impl Fn(i64) -> Result<String, Error> + Send,
    ) -> Result<StagedAfsCommand, CoordinatorError> {
        let at = now.checked_mul(1000).ok_or(CoordinatorError::Invalid)?;
        self.stage_inner(
            actor,
            now,
            BTreeMap::from([(owner.id.clone(), owner.clone())]),
            StagingInput::Snapshot {
                owner: owner.id,
                paths,
                at,
            },
            local_time,
        )
        .await
    }
    pub fn new(
        reads: Arc<AfsReadServices>,
        catalog: Arc<AfsCatalog>,
        access: AccessDirectory,
        participants: Vec<StorageParticipant>,
        settings: AfsStagingSettings,
    ) -> Result<Self, CoordinatorError> {
        let mut selected = BTreeMap::new();
        if participants.is_empty()
            || participants.len() > 256
            || !(1..=16_384).contains(&settings.plan.max_entries)
            || !(1..=256).contains(&settings.plan.max_steps)
            || !(1024..=8_388_608).contains(&settings.max_inventory_bytes)
            || !(1..=128).contains(&settings.max_concurrent)
        {
            return Err(CoordinatorError::Invalid);
        }
        for participant in participants {
            if selected
                .insert(participant.resource().to_owned(), participant)
                .is_some()
            {
                return Err(CoordinatorError::Invalid);
            }
        }
        Ok(Self {
            reads,
            catalog,
            access,
            participants: selected,
            settings,
            budget: tokio::sync::Semaphore::new(settings.max_concurrent),
        })
    }
    pub async fn stage(
        &self,
        actor: &str,
        now: i64,
        owners: BTreeMap<String, Owner>,
        command: Command,
        local_time: impl Fn(i64) -> Result<String, Error> + Send,
        replacement: Option<StagedContent>,
    ) -> Result<StagedAfsCommand, CoordinatorError> {
        self.stage_inner(
            actor,
            now,
            owners,
            StagingInput::Command {
                command,
                replacement,
            },
            local_time,
        )
        .await
    }
    /// Multi-file upload with a single native owner and explicit no-overwrite
    /// semantics. The manifest supplies complete already verified private files.
    pub async fn stage_uploads(
        &self,
        actor: &str,
        now: i64,
        owner: Owner,
        files: BTreeMap<LogicalPath, StagedContent>,
        local_time: impl Fn(i64) -> Result<String, Error> + Send,
    ) -> Result<StagedAfsCommand, CoordinatorError> {
        if files.is_empty() || files.len() > self.settings.plan.max_steps {
            return Err(CoordinatorError::Busy);
        }
        let files = files
            .into_iter()
            .map(|(path, content)| {
                (
                    Place {
                        owner: owner.id.clone(),
                        path,
                    },
                    content,
                )
            })
            .collect();
        self.stage_inner(
            actor,
            now,
            BTreeMap::from([(owner.id.clone(), owner)]),
            StagingInput::Uploads(files),
            local_time,
        )
        .await
    }
    async fn stage_inner(
        &self,
        actor: &str,
        now: i64,
        owners: BTreeMap<String, Owner>,
        input: StagingInput,
        local_time: impl Fn(i64) -> Result<String, Error> + Send,
    ) -> Result<StagedAfsCommand, CoordinatorError> {
        let _budget = self
            .budget
            .try_acquire()
            .map_err(|_| CoordinatorError::Busy)?;
        let roles = match &input {
            StagingInput::Command { command, .. } => roles(command),
            StagingInput::Uploads(files) => files
                .keys()
                .map(|p| (p.owner.clone(), AfsAccess::Write))
                .collect(),
            StagingInput::Metadata(owner) | StagingInput::Snapshot { owner, .. } => {
                BTreeMap::from([(owner.clone(), AfsAccess::Write)])
            }
        };
        if owners.len() != roles.len()
            || owners
                .iter()
                .any(|(id, owner)| id != &owner.id || !roles.contains_key(id))
        {
            return Err(CoordinatorError::Invalid);
        }
        let context = self
            .access
            .current(actor)
            .await
            .map_err(|_| CoordinatorError::Unavailable)?
            .ok_or_else(|| CoordinatorError::Business("not_found".into()))?;
        let mut observed = Vec::new();
        // Check every source/destination before any copy can create an artifact.
        for (id, mode) in roles {
            let owner = owners.get(&id).ok_or(CoordinatorError::Invalid)?;
            let view = self
                .reads
                .observe(actor, now, owner)
                .await
                .map_err(read_failure)?;
            if mode == AfsAccess::Write {
                authorize_change(&context, owner.kind, Change::Update, &view.owner.scope, now)
                    .map_err(|_| CoordinatorError::Business("forbidden".into()))?;
            }
            let location = self.catalog.location_for(&view.owner)?;
            observed.push((
                OwnerSelection {
                    owner: owner.clone(),
                    access: mode,
                    location,
                },
                view,
            ));
        }
        let resource = observed
            .first()
            .ok_or(CoordinatorError::Invalid)?
            .0
            .location
            .resource
            .clone();
        if observed
            .iter()
            .any(|(o, _)| o.location.resource != resource)
        {
            return Err(CoordinatorError::Business(
                "unsupported_native_behavior".into(),
            ));
        }
        let participant = self
            .participants
            .get(&resource)
            .ok_or(CoordinatorError::Invalid)?;
        let mut selections = Vec::new();
        let mut observations = BTreeMap::new();
        let mut trees = BTreeMap::new();
        for (selection, view) in observed {
            observations.insert(
                selection.owner.id.clone(),
                StagingObservation {
                    native_revision: view.owner.revision.clone(),
                    files_revision: view.revision.clone(),
                },
            );
            let tree = if let Some(tree) = view.tree {
                OwnerTree::existing(tree).map_err(staging_failure)?
            } else {
                let tree = OwnerTree::capture(
                    participant,
                    &selection.location,
                    self.settings.plan.max_entries,
                    self.settings.max_inventory_bytes,
                )
                .await
                .map_err(staging_failure)?;
                if !tree.is_absent() {
                    return Err(CoordinatorError::Precondition);
                }
                tree
            };
            trees.insert(selection.owner.id.clone(), tree);
            selections.push(selection);
        }
        let mut captures = Vec::new();
        let publication = match input {
            StagingInput::Command {
                command,
                replacement,
            } => stage_selected(
                participant,
                trees,
                command,
                self.settings.plan,
                local_time,
                replacement,
            )
            .await
            .map_err(staging_failure)?,
            StagingInput::Metadata(owner) => {
                let selected = trees.remove(&owner).ok_or(CoordinatorError::Invalid)?;
                if selected.is_absent() {
                    return Err(CoordinatorError::Precondition);
                }
                // No byte effects; admission still verifies the complete native
                // selection and current write permission under retained locks.
                let tree = selected.into_tree();
                PlannedAfs {
                    trees: vec![tree],
                    changes: Vec::new(),
                }
            }
            StagingInput::Snapshot { owner, paths, at } => {
                let selected = trees.remove(&owner).ok_or(CoordinatorError::Invalid)?;
                let group = openmis_coordination::afs::snapshots::capture(
                    participant,
                    owner,
                    selected,
                    paths,
                    at,
                    self.settings.plan,
                    local_time,
                )
                .await
                .map_err(staging_failure)?;
                captures = group.entries;
                group.publication
            }
            StagingInput::Uploads(files) => openmis_coordination::afs::stage_uploads(
                participant,
                trees,
                files,
                self.settings.plan,
                local_time,
            )
            .await
            .map_err(staging_failure)?,
        };
        Ok(StagedAfsCommand {
            owners: selections,
            resource,
            publication,
            observations,
            captures,
        })
    }
}
fn roles(command: &Command) -> BTreeMap<String, AfsAccess> {
    let pairs = match command {
        Command::CreateDirectory { target } | Command::CreateFile { target } => {
            vec![(&target.owner, AfsAccess::Write)]
        }
        Command::Copy { source, target } => vec![
            (&source.owner, AfsAccess::Read),
            (&target.owner, AfsAccess::Write),
        ],
        Command::Move { source, target } | Command::Restore { source, target } => vec![
            (&source.owner, AfsAccess::Write),
            (&target.owner, AfsAccess::Write),
        ],
        Command::Replace { source }
        | Command::Trash { source }
        | Command::Purge { source }
        | Command::Snapshot { source, .. } => vec![(&source.owner, AfsAccess::Write)],
    };
    let mut result = BTreeMap::new();
    for (id, mode) in pairs {
        result
            .entry(id.clone())
            .and_modify(|held| {
                if mode == AfsAccess::Write {
                    *held = mode;
                }
            })
            .or_insert(mode);
    }
    result
}
fn read_failure(error: StorageError) -> CoordinatorError {
    match error {
        StorageError::NotFound => CoordinatorError::Business("not_found".into()),
        StorageError::Capacity => CoordinatorError::Busy,
        _ => CoordinatorError::Unavailable,
    }
}
fn staging_failure(error: AfsError) -> CoordinatorError {
    match error {
        AfsError::Storage(e) => e.into(),
        AfsError::Rule(Error::Capacity) => CoordinatorError::Busy,
        AfsError::Rule(Error::Unsupported) => {
            CoordinatorError::Business("unsupported_native_behavior".into())
        }
        AfsError::Rule(
            Error::AlreadyExists
            | Error::InvalidState
            | Error::Immutable
            | Error::Cycle
            | Error::NotFile
            | Error::NotDirectory,
        ) => CoordinatorError::Conflict,
        AfsError::Rule(_) => CoordinatorError::Precondition,
    }
}
