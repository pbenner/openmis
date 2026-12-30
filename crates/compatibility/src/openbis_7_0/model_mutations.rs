//! Native metadata transaction plans. Only the coordinator may consume a plan
//! after persisting its chosen identifiers and source-bound activation intent.
mod apply;
mod fields;
mod validation;
use super::{
    access::AccessDirectory,
    model_inspection,
    mutations::{
        MutationError, database_error,
        identifiers::{NativeSequence, SequencePreview, preview_sequence_in},
        transaction::TransactionSeal,
    },
};
use openmis_domain::{
    authorization::instance_administrator,
    metadata::preview::{
        self, Assessment, Change, ChangeKind, DefinitionKey, DefinitionKind, TargetDefinition,
    },
};
use sqlx::PgConnection;
use std::collections::{BTreeMap, BTreeSet};

pub struct ModelWriter {
    access: AccessDirectory,
    max_bytes: usize,
}
pub struct PlannedModel {
    actor: String,
    actor_key: i64,
    desired: Vec<TargetDefinition>,
    managed: Vec<DefinitionKey>,
    assessment: Assessment,
    ids: BTreeMap<DefinitionKey, i64>,
    events: BTreeMap<DefinitionKey, i64>,
    sequences: Vec<SequencePreview>,
    allocations: Vec<String>,
    seal: TransactionSeal,
    applied_revision: Option<String>,
    max_bytes: usize,
}
fn read_error(error: super::records::ReadError) -> MutationError {
    match error {
        super::records::ReadError::Invalid => MutationError::Invalid,
        super::records::ReadError::Capacity => MutationError::Busy,
        _ => MutationError::Unavailable,
    }
}
async fn administrator(
    connection: &mut PgConnection,
    access: &AccessDirectory,
    actor: &str,
) -> Result<i64, MutationError> {
    let id = actor
        .parse::<i64>()
        .ok()
        .filter(|v| *v > 0)
        .ok_or(MutationError::Invalid)?;
    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
            .fetch_one(&mut *connection)
            .await
            .map_err(database_error)?;
    let context = access
        .current_in(connection, actor)
        .await
        .map_err(|_| MutationError::Unavailable)?
        .ok_or(MutationError::Forbidden)?;
    if !instance_administrator(&context, now) {
        return Err(MutationError::Forbidden);
    }
    Ok(id)
}
impl ModelWriter {
    pub fn new(access: AccessDirectory, max_bytes: usize) -> Result<Self, MutationError> {
        if !(1024..=64 * 1024 * 1024).contains(&max_bytes) {
            return Err(MutationError::Invalid);
        }
        Ok(Self { access, max_bytes })
    }
    pub async fn validate_in(
        &self,
        connection: &mut PgConnection,
        actor: &str,
        expected_revision: &str,
        desired: Vec<TargetDefinition>,
        managed: Vec<DefinitionKey>,
    ) -> Result<PlannedModel, MutationError> {
        if desired.len() > 65_536 || managed.len() > 65_536 {
            return Err(MutationError::Invalid);
        }
        for definition in &desired {
            fields::validate(definition)?;
            validation::definition(definition)?;
        }
        validation::bindings(&desired)?;
        // Global metadata activation is rare and affects validation of every
        // record. The existing ordinary writers take SHARE on these same tables.
        // NOWAIT avoids holding control-admission locks while waiting on them.
        sqlx::query("LOCK TABLE persons,authorization_groups,authorization_group_persons,role_assignments IN SHARE MODE NOWAIT").execute(&mut *connection).await.map_err(database_error)?;
        let actor_key = administrator(connection, &self.access, actor).await?;
        sqlx::query("LOCK TABLE sample_types,experiment_types,data_set_types,property_types,data_types,sample_type_property_types,experiment_type_property_types,data_set_type_property_types,controlled_vocabularies,controlled_vocabulary_terms,scripts,semantic_annotations,type_groups,sample_type_type_groups IN SHARE ROW EXCLUSIVE MODE NOWAIT").execute(&mut *connection).await.map_err(database_error)?;
        // Protect impact counts and restoration/history dependencies against
        // phantoms until the native participant has committed or rolled back.
        sqlx::query("LOCK TABLE samples_all,experiments_all,data_all,sample_properties,experiment_properties,data_set_properties,sample_properties_history,experiment_properties_history,data_set_properties_history,external_data IN SHARE MODE NOWAIT").execute(&mut *connection).await.map_err(database_error)?;
        let native = model_inspection::inspect_in(connection, &desired, &managed, self.max_bytes)
            .await
            .map_err(read_error)?;
        let assessment =
            preview::assess(expected_revision, &desired, &managed, &native).map_err(|e| {
                if e == preview::PreviewError::Stale {
                    MutationError::Precondition
                } else {
                    MutationError::Invalid
                }
            })?;
        if !assessment.can_apply() {
            return Err(MutationError::Unsupported);
        }
        let keys: Vec<_> = assessment.changes.iter().map(|c| c.key.clone()).collect();
        let mut ids = model_inspection::identities_in(connection, &keys, self.max_bytes)
            .await
            .map_err(read_error)?;
        let mut needed: BTreeMap<NativeSequence, Vec<DefinitionKey>> = BTreeMap::new();
        for change in &assessment.changes {
            if change.kind == ChangeKind::Addition {
                needed
                    .entry(fields::sequence(&change.key)?)
                    .or_default()
                    .push(change.key.clone());
            }
            if change.kind == ChangeKind::Removal
                && matches!(
                    change.key.kind,
                    DefinitionKind::Property | DefinitionKind::Vocabulary
                )
            {
                needed
                    .entry(NativeSequence::MetadataEvent)
                    .or_default()
                    .push(change.key.clone());
            }
        }
        let mut sequences = Vec::new();
        let mut allocations = Vec::new();
        let mut events = BTreeMap::new();
        for (sequence, keys) in needed {
            let reserved = preview_sequence_in(
                connection,
                sequence,
                u32::try_from(keys.len()).map_err(|_| MutationError::Invalid)?,
            )
            .await?;
            for (key, id) in keys.into_iter().zip(reserved.values()) {
                allocations.push(format!("{}:{id}", sequence.name()));
                if sequence == NativeSequence::MetadataEvent {
                    events.insert(key, *id);
                } else {
                    ids.insert(key, *id);
                }
            }
            sequences.push(reserved);
        }
        if allocations.iter().collect::<BTreeSet<_>>().len() != allocations.len() {
            return Err(MutationError::Invalid);
        }
        let seal = TransactionSeal::capture(connection).await?;
        Ok(PlannedModel {
            actor: actor.into(),
            actor_key,
            desired,
            managed,
            assessment,
            ids,
            events,
            sequences,
            allocations,
            seal,
            applied_revision: None,
            max_bytes: self.max_bytes,
        })
    }
}
impl PlannedModel {
    pub fn allocated_ids(&self) -> &[String] {
        &self.allocations
    }
    pub fn assessment(&self) -> &Assessment {
        &self.assessment
    }
    pub fn native_revision(&self) -> Option<&str> {
        self.applied_revision.as_deref()
    }
    pub fn desired(&self) -> &[TargetDefinition] {
        &self.desired
    }
    pub async fn apply_in(
        &mut self,
        connection: &mut PgConnection,
        reason: &str,
    ) -> Result<(), MutationError> {
        self.seal.check(connection).await?;
        if self.applied_revision.is_some()
            || reason.is_empty()
            || reason.chars().count() > 2000
            || reason.contains('\0')
        {
            return Err(MutationError::Invalid);
        }
        if model_inspection::revision_in(connection, self.max_bytes)
            .await
            .map_err(read_error)?
            != self.assessment.native_revision
        {
            return Err(MutationError::Changed);
        }
        for sequence in self.sequences.drain(..) {
            sequence.consume_in(connection).await?;
        }
        let mut changes: Vec<_> = self
            .assessment
            .changes
            .iter()
            .filter(|c| c.kind != ChangeKind::Equivalent)
            .collect();
        let source_order: BTreeMap<_, _> = self
            .desired
            .iter()
            .enumerate()
            .map(|(i, d)| (&d.key, i))
            .collect();
        changes.sort_by_key(|c| {
            (
                fields::order(c),
                source_order.get(&c.key).copied().unwrap_or(usize::MAX),
            )
        });
        for change in changes {
            let id = *self.ids.get(&change.key).ok_or(MutationError::Changed)?;
            apply::change(
                connection,
                change,
                id,
                self.actor_key,
                self.events.get(&change.key).copied(),
                reason,
            )
            .await?;
        }
        let after =
            model_inspection::inspect_in(connection, &self.desired, &self.managed, self.max_bytes)
                .await
                .map_err(read_error)?;
        let check = preview::assess(&after.revision, &self.desired, &self.managed, &after)
            .map_err(|_| MutationError::Changed)?;
        if !check.can_apply() || !check.no_op() {
            return Err(MutationError::Changed);
        }
        self.applied_revision = Some(after.revision);
        Ok(())
    }
    pub async fn recheck_in(
        &self,
        connection: &mut PgConnection,
        access: &AccessDirectory,
    ) -> Result<(), MutationError> {
        self.seal.check(connection).await?;
        if administrator(connection, access, &self.actor).await? != self.actor_key
            || self.applied_revision.as_deref()
                != Some(
                    &model_inspection::revision_in(connection, self.max_bytes)
                        .await
                        .map_err(read_error)?,
                )
        {
            return Err(MutationError::Changed);
        }
        Ok(())
    }
}
