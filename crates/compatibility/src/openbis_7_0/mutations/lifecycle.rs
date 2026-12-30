//! Lifecycle plans run only inside coordinator-owned native transactions.
mod apply;
mod state;
use super::{
    MutationError, database_error,
    identifiers::{NativeSequence, SequencePreview, preview_sequence_in},
    locking, research,
    transaction::{self, TransactionSeal},
};
use crate::openbis_7_0::{
    access::AccessDirectory,
    definitions::entity_type_in,
    records::{ReadBarrier, RecordKind, RecordReader, query, query_resource, record_resource},
};
use openmis_domain::{
    authorization::{AccessContext, Action, Grant, authorize, instance_administrator},
    entities::{
        lifecycle::DeletionReason,
        mutations::{Change, RecordClass, authorize_change},
    },
    metadata::{definitions::EntityKind, validation::validate_shape},
};
use serde_json::Value;
use sqlx::PgConnection;
use state::{Key, State};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone)]
pub enum LifecycleCommand {
    Delete {
        kind: RecordKind,
        id: String,
        expected_revision: String,
        reason: DeletionReason,
    },
    /// Native restoration restores the whole batch containing this record.
    Restore {
        kind: RecordKind,
        id: String,
        expected_revision: String,
    },
    Archive {
        id: String,
        expected_revision: String,
    },
    Unarchive {
        id: String,
        expected_revision: String,
    },
}
impl LifecycleCommand {
    pub fn kind(&self) -> RecordKind {
        match self {
            Self::Delete { kind, .. } | Self::Restore { kind, .. } => *kind,
            _ => RecordKind::Datasets,
        }
    }
    pub fn id(&self) -> &str {
        match self {
            Self::Delete { id, .. }
            | Self::Restore { id, .. }
            | Self::Archive { id, .. }
            | Self::Unarchive { id, .. } => id,
        }
    }
    fn revision(&self) -> &str {
        match self {
            Self::Delete {
                expected_revision, ..
            }
            | Self::Restore {
                expected_revision, ..
            }
            | Self::Archive {
                expected_revision, ..
            }
            | Self::Unarchive {
                expected_revision, ..
            } => expected_revision,
        }
    }
    fn change(&self) -> Change {
        match self {
            Self::Delete { .. } => Change::Delete,
            Self::Restore { .. } => Change::Restore,
            Self::Archive { .. } => Change::Archive,
            Self::Unarchive { .. } => Change::Unarchive,
        }
    }
}
pub struct LifecycleWriter<B> {
    access: AccessDirectory,
    reader: RecordReader<B>,
}
pub struct PlannedLifecycle {
    command: LifecycleCommand,
    actor: String,
    actor_key: i64,
    state: State,
    heads: BTreeMap<Key, query::Head>,
    definitions: BTreeMap<(RecordKind, String), String>,
    batch: Option<i64>,
    registrator: Option<i64>,
    allocation: Option<SequencePreview>,
    allocations: Vec<String>,
    scopes: Vec<String>,
    seal: TransactionSeal,
    fingerprint: Vec<Value>,
    applied: bool,
    access: AccessDirectory,
    authorized_context: AccessContext,
    post_grants: Option<Vec<Grant>>,
}
fn class(kind: RecordKind) -> RecordClass {
    match kind {
        RecordKind::Spaces => RecordClass::Space,
        RecordKind::Projects => RecordClass::Project,
        RecordKind::Collections => RecordClass::Collection,
        RecordKind::Objects => RecordClass::Object,
        RecordKind::Datasets => RecordClass::Dataset,
    }
}
fn entity_kind(kind: RecordKind) -> Result<EntityKind, MutationError> {
    match kind {
        RecordKind::Collections => Ok(EntityKind::Collection),
        RecordKind::Objects => Ok(EntityKind::Object),
        RecordKind::Datasets => Ok(EntityKind::Dataset),
        _ => Err(MutationError::Unsupported),
    }
}
impl<B: ReadBarrier> LifecycleWriter<B> {
    pub fn new(access: AccessDirectory, reader: RecordReader<B>) -> Self {
        Self { access, reader }
    }
    pub async fn validate_in(
        &self,
        c: &mut PgConnection,
        actor: &str,
        command: LifecycleCommand,
    ) -> Result<PlannedLifecycle, MutationError> {
        let actor_key = actor
            .parse::<i64>()
            .ok()
            .filter(|id| *id > 0)
            .ok_or(MutationError::Invalid)?;
        if command.id().is_empty() || command.id().len() > 512 || command.id().contains('\0') {
            return Err(MutationError::Invalid);
        }
        if command.revision().is_empty() || command.revision().len() > 256 {
            return Err(MutationError::Precondition);
        }
        let permanent = matches!(command.kind(), RecordKind::Spaces | RecordKind::Projects);
        transaction::lock_access(c, permanent).await?;
        let (context, now) = transaction::context(c, &self.access, actor).await?;
        let first = locking::visible(c, &context, now, command.kind(), command.id()).await?;
        authorize_change(
            &context,
            class(first.kind),
            command.change(),
            &first.scope,
            now,
        )
        .map_err(|_| MutationError::Forbidden)?;
        locking::definitions(c).await?;
        state::locks(c).await?;
        let head = locking::visible(c, &context, now, command.kind(), command.id()).await?;
        if head != first {
            return Err(MutationError::Changed);
        }
        let current = self
            .reader
            .transaction_record(c, actor, command.kind(), command.id())
            .await
            .map_err(|error| match error {
                crate::openbis_7_0::records::ReadError::NotFound => MutationError::NotFound,
                _ => MutationError::Unavailable,
            })?;
        if current.revision() != command.revision() {
            return Err(MutationError::Precondition);
        }
        let restore = command.change() == Change::Restore;
        let noop = matches!(command.change(), Change::Archive | Change::Unarchive);
        let state = if noop || permanent {
            State::single(c, &head).await?
        } else {
            State::discover(c, &head, restore).await?
        };
        if noop {
            let row = &state.rows[&(head.kind, head.technical_id)];
            if row["data_set_kind"] != "CONTAINER" {
                return Err(MutationError::Unsupported);
            }
            // This verified fixture has no physical archiver. Container requests
            // are native no-ops; never simulate an archive by changing an enum.
        }
        let batch = state.deletion;
        let registrator = if let Some(batch) = batch {
            Some(
                sqlx::query_scalar("SELECT pers_id_registerer FROM deletions WHERE id=$1")
                    .bind(batch)
                    .fetch_one(&mut *c)
                    .await
                    .map_err(database_error)?,
            )
        } else {
            None
        };
        let mut heads = BTreeMap::new();
        let mut definitions = BTreeMap::new();
        let affected: BTreeSet<_> = state
            .selection
            .members
            .union(&state.touched)
            .copied()
            .collect();
        for key in affected {
            let row = state.rows.get(&key).ok_or(MutationError::Unsupported)?;
            let id = state::public_id(key.0, row)?;
            let current = locking::visible(c, &context, now, key.0, id).await?;
            if state.selection.members.contains(&key) {
                authorize_change(
                    &context,
                    class(key.0),
                    command.change(),
                    &current.scope,
                    now,
                )
                .map_err(|_| MutationError::Forbidden)?;
            }
            if let Some(code) = &current.type_code {
                let definition = entity_type_in(c, entity_kind(key.0)?, code)
                    .await
                    .map_err(|_| MutationError::Unavailable)?
                    .ok_or(MutationError::Unsupported)?
                    .entity;
                let native = research::read(c, &current).await?;
                let properties = research::record_properties(&native)?;
                // Lifecycle changes preserve all properties. Reject definitions
                // requiring unimplemented dynamic/managed behavior on affected
                // records, including neighbors whose modification data changes.
                validate_shape(&definition, properties, Some(properties))?;
                if command.change() == Change::Delete
                    && state.selection.roots.contains(&key)
                    && definition
                        .dataset_options
                        .as_ref()
                        .is_some_and(|o| o.deletion_disallow == Some(true))
                {
                    return Err(MutationError::Protected);
                }
                definitions.insert((key.0, code.clone()), definition.revision);
            }
            heads.insert(key, current);
        }
        guard(c, &state, &command).await?;
        if restore {
            restore_permission(
                &context,
                now,
                actor_key,
                registrator,
                &heads,
                &state.selection.members,
            )?;
        }
        let allocation = if command.change() == Change::Delete && !permanent {
            Some(preview_sequence_in(c, NativeSequence::Deletion, 1).await?)
        } else {
            None
        };
        let batch = allocation.as_ref().map(|p| p.values()[0]).or(batch);
        let allocations = allocation
            .as_ref()
            .map(|p| p.values().iter().map(|v| format!("deletion:{v}")).collect())
            .unwrap_or_default();
        let mut scopes: BTreeSet<_> = heads
            .values()
            .map(|h| record_resource(h.kind, &h.id))
            .collect();
        // Incoming semantic relations can disappear without changing the owner
        // property rows. Publish all research query domains for the batch.
        scopes.extend(state::RESEARCH.into_iter().map(query_resource));
        if permanent {
            scopes.insert(crate::openbis_7_0::records::ACCESS_RESOURCE.into());
        }
        for h in heads.values() {
            scopes.insert(query_resource(h.kind));
        }
        let fingerprint = fingerprint(&state, c, batch).await?;
        let seal = TransactionSeal::capture(c).await?;
        Ok(PlannedLifecycle {
            command,
            actor: actor.into(),
            actor_key,
            state,
            heads,
            definitions,
            batch,
            registrator,
            allocation,
            allocations,
            scopes: scopes.into_iter().collect(),
            seal,
            fingerprint,
            applied: false,
            access: self.access.clone(),
            authorized_context: context,
            post_grants: None,
        })
    }
}
async fn fingerprint(
    state: &State,
    c: &mut PgConnection,
    batch: Option<i64>,
) -> Result<Vec<Value>, MutationError> {
    let mut out = state.fingerprint(c).await?;
    if let Some(batch) = batch {
        let deletion: Option<Value> =
            sqlx::query_scalar("SELECT to_jsonb(d) FROM deletions d WHERE id=$1")
                .bind(batch)
                .fetch_optional(c)
                .await
                .map_err(database_error)?;
        out.push(deletion.unwrap_or(Value::Null));
    }
    Ok(out)
}
fn restore_permission(
    context: &AccessContext,
    now: i64,
    actor: i64,
    registrator: Option<i64>,
    heads: &BTreeMap<Key, query::Head>,
    members: &BTreeSet<Key>,
) -> Result<(), MutationError> {
    if registrator == Some(actor)
        || instance_administrator(context, now)
        || members.iter().any(|key| {
            authorize(context, Action::ManagePermissions, &heads[key].scope, now).is_ok()
        })
    {
        Ok(())
    } else {
        Err(MutationError::Forbidden)
    }
}
async fn guard(
    c: &mut PgConnection,
    state: &State,
    command: &LifecycleCommand,
) -> Result<(), MutationError> {
    if command.change() == Change::Restore {
        // A batch never resurrects an owner belonging to a different deletion.
        // Restore only the recorded placement; relocation needs a separate,
        // verified command and is not inferred from a missing/deleted owner.
        for key in &state.selection.members {
            let row = &state.rows[key];
            let parents: &[(RecordKind, &str)] = match key.0 {
                RecordKind::Collections => &[],
                RecordKind::Objects => &[
                    (RecordKind::Collections, "expe_id"),
                    (RecordKind::Objects, "samp_id_part_of"),
                ],
                RecordKind::Datasets => &[
                    (RecordKind::Collections, "expe_id"),
                    (RecordKind::Objects, "samp_id"),
                ],
                _ => return Err(MutationError::Unsupported),
            };
            for &(kind, column) in parents {
                let Some(id) = state::optional(row, column) else {
                    continue;
                };
                if state.selection.members.contains(&(kind, id)) {
                    continue;
                }
                let live: bool = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
                    "SELECT EXISTS(SELECT 1 FROM {} WHERE id=$1 AND del_id IS NULL)",
                    locking::table(kind)
                )))
                .bind(id)
                .fetch_one(&mut *c)
                .await
                .map_err(database_error)?;
                if !live {
                    return Err(MutationError::Conflict);
                }
            }
        }
    }
    if command.change() != Change::Delete {
        return Ok(());
    }
    if matches!(command.kind(), RecordKind::Spaces | RecordKind::Projects) {
        let key = *state
            .selection
            .roots
            .first()
            .ok_or(MutationError::Invalid)?;
        let row = &state.rows[&key];
        if row["frozen"] == true || row["space_frozen"] == true {
            return Err(MutationError::Protected);
        }
        let sql = if key.0 == RecordKind::Spaces {
            "SELECT EXISTS(SELECT 1 FROM projects WHERE space_id=$1) OR EXISTS(SELECT 1 FROM samples_all WHERE space_id=$1)"
        } else {
            "SELECT EXISTS(SELECT 1 FROM experiments_all WHERE proj_id=$1) OR EXISTS(SELECT 1 FROM samples_all WHERE proj_id=$1)"
        };
        let nonempty: bool = sqlx::query_scalar(sql)
            .bind(key.1)
            .fetch_one(&mut *c)
            .await
            .map_err(database_error)?;
        if nonempty {
            return Err(MutationError::Conflict);
        }
        if key.0 == RecordKind::Projects {
            let attachments: bool =
                sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM attachments WHERE proj_id=$1)")
                    .bind(key.1)
                    .fetch_one(c)
                    .await
                    .map_err(database_error)?;
            if attachments {
                return Err(MutationError::Unsupported);
            }
        }
        return Ok(());
    }
    for key in &state.selection.members {
        let row = &state.rows[key];
        let fields: &[&str] = match key.0 {
            RecordKind::Collections => &["frozen", "proj_frozen"],
            RecordKind::Objects => &[
                "frozen",
                "space_frozen",
                "proj_frozen",
                "expe_frozen",
                "cont_frozen",
            ],
            RecordKind::Datasets => &["frozen", "expe_frozen", "samp_frozen"],
            _ => return Err(MutationError::Unsupported),
        };
        if fields.iter().any(|name| row[*name] == true) {
            return Err(MutationError::Protected);
        }
        if row["afs_data"] == true {
            return Err(MutationError::Unsupported);
        }
        if key.0 == RecordKind::Datasets && row["data_set_kind"] == "PHYSICAL" {
            let status: String = sqlx::query_scalar("SELECT status FROM external_data WHERE id=$1")
                .bind(key.1)
                .fetch_one(&mut *c)
                .await
                .map_err(database_error)?;
            // Bundled DataSetArchivingStatus.isDeletable, checked against the
            // independent AVAILABLE/LOCKED native lifecycle observations.
            match status.as_str() {
                "AVAILABLE" | "LOCKED" | "ARCHIVED" => {}
                "UNARCHIVE_PENDING" | "ARCHIVE_PENDING" | "BACKUP_PENDING" => {
                    return Err(MutationError::Conflict);
                }
                _ => return Err(MutationError::Unsupported),
            }
        }
    }
    for (kind, edges, parent, child, flags) in [
        (
            RecordKind::Objects,
            &state.sample_edges,
            "sample_id_parent",
            "sample_id_child",
            &["parent_frozen", "child_frozen"][..],
        ),
        (
            RecordKind::Datasets,
            &state.dataset_edges,
            "data_id_parent",
            "data_id_child",
            &[
                "parent_frozen",
                "child_frozen",
                "cont_frozen",
                "comp_frozen",
            ][..],
        ),
    ] {
        for edge in edges.iter().filter(|r| r["del_id"].is_null()) {
            if [parent, child].iter().any(|column| {
                state::optional(edge, column)
                    .is_some_and(|id| state.selection.members.contains(&(kind, id)))
            }) && flags.iter().any(|flag| edge[*flag] == true)
            {
                return Err(MutationError::Protected);
            }
        }
    }
    Ok(())
}
impl PlannedLifecycle {
    pub fn id(&self) -> &str {
        self.command.id()
    }
    pub fn kind(&self) -> RecordKind {
        self.command.kind()
    }
    pub fn deletion_id(&self) -> Option<i64> {
        self.batch
    }
    pub fn allocated_ids(&self) -> &[String] {
        &self.allocations
    }
    pub fn publication_scopes(&self) -> &[String] {
        &self.scopes
    }
    pub async fn recheck_in(
        &self,
        c: &mut PgConnection,
        access: &AccessDirectory,
    ) -> Result<(), MutationError> {
        self.seal.check(c).await?;
        if !self.applied {
            return Err(MutationError::Changed);
        }
        let (context, now) = transaction::context(c, access, &self.actor).await?;
        let permanent = matches!(self.kind(), RecordKind::Spaces | RecordKind::Projects);
        let authorization = if permanent {
            let expected = self.post_grants.as_ref().ok_or(MutationError::Changed)?;
            if context.identity != self.authorized_context.identity
                || context.project_authorization != self.authorized_context.project_authorization
                || context.grants.len() != expected.len()
                || !context.grants.iter().all(|g| expected.contains(g))
            {
                return Err(MutationError::Changed);
            }
            // Deleting one's own empty scope intentionally removes its grant.
            // Exclusive access locks and an exact post-delete grant check allow
            // only that planned revocation, with identity expiry checked above.
            &self.authorized_context
        } else {
            &context
        };
        for (key, head) in &self.heads {
            if !permanent && locking::visible(c, &context, now, head.kind, &head.id).await? != *head
            {
                return Err(MutationError::Changed);
            }
            if self.state.selection.members.contains(key) {
                authorize_change(
                    authorization,
                    class(head.kind),
                    self.command.change(),
                    &head.scope,
                    now,
                )
                .map_err(|_| MutationError::Forbidden)?;
            }
        }
        if self.command.change() == Change::Restore {
            restore_permission(
                &context,
                now,
                self.actor_key,
                self.registrator,
                &self.heads,
                &self.state.selection.members,
            )?;
        }
        for ((kind, code), revision) in &self.definitions {
            let definition = entity_type_in(c, entity_kind(*kind)?, code)
                .await
                .map_err(|_| MutationError::Unavailable)?
                .ok_or(MutationError::Changed)?;
            if definition.entity.revision != *revision {
                return Err(MutationError::Changed);
            }
        }
        if fingerprint(&self.state, c, self.batch).await? != self.fingerprint {
            return Err(MutationError::Changed);
        }
        Ok(())
    }
}
