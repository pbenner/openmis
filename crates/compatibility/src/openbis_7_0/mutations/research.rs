//! Metadata/value updates of existing research records. Native records and
//! references stay locked from precondition checking through coordinator prepare.
//! Creation and movement use separate commands so omitted fields cannot move an
//! existing record accidentally.
mod create;
pub(in crate::openbis_7_0::mutations) mod movement;
use super::{
    MutationError, NativeMutationRules, database_error, locking,
    property_storage::{PropertyPlan, PropertyRequest},
    transaction::{self, TransactionSeal},
};
use crate::openbis_7_0::{
    access::AccessDirectory,
    behaviors::{self, ValidationRequest},
    definitions::entity_type_in,
    records::{
        CanonicalRecord, ReadBarrier, RecordKind, RecordReader, query, query_resource,
        record_resource,
    },
};
pub use create::{
    CreatePlacement, CreationKind, DatasetOwner, PhysicalRegistration, PlannedCreation,
    ResearchCreation,
};
pub use movement::Movement;
use openmis_domain::{
    entities::{
        mutations::{Change, RecordClass, authorize_change},
        values::{Multiplicity, Properties, PropertyValue, ScalarValue},
    },
    metadata::definitions::EntityKind,
};
use sqlx::{PgConnection, Row};
use std::collections::{BTreeMap, BTreeSet};

pub type Metadata = BTreeMap<String, String>;
pub type PropertyPatch = BTreeMap<String, Option<PropertyValue>>;
#[derive(Debug, Clone)]
pub struct ResearchUpdate {
    pub kind: EntityKind,
    pub id: String,
    pub expected_revision: String,
    /// Omitted keys are untouched; None explicitly unsets an optional property.
    pub properties: PropertyPatch,
    /// None leaves native metadata unchanged; an empty map clears it.
    pub metadata: Option<Metadata>,
    /// An explicit placement operation; omission retains all native ownership.
    pub movement: Option<Movement>,
}
pub struct ResearchWriter<B> {
    access: AccessDirectory,
    reader: RecordReader<B>,
    rules: NativeMutationRules,
}
pub struct PlannedResearch {
    command: ResearchUpdate,
    actor: String,
    actor_key: i64,
    head: query::Head,
    properties: PropertyPlan,
    normalized: Properties,
    definition_revision: String,
    metadata: Option<String>,
    movement: Option<movement::Plan>,
    allocations: Vec<String>,
    scopes: Vec<String>,
    seal: TransactionSeal,
    applied_revision: Option<String>,
    applied: bool,
}
impl<B: ReadBarrier> ResearchWriter<B> {
    pub fn new(access: AccessDirectory, reader: RecordReader<B>) -> Self {
        Self {
            access,
            reader,
            rules: NativeMutationRules::default(),
        }
    }
    pub fn with_native_rules(mut self, rules: NativeMutationRules) -> Self {
        self.rules = rules;
        self
    }
    pub async fn update_in(
        &self,
        c: &mut PgConnection,
        actor: &str,
        command: ResearchUpdate,
    ) -> Result<PlannedResearch, MutationError> {
        let actor_key = actor
            .parse::<i64>()
            .ok()
            .filter(|k| *k > 0)
            .ok_or(MutationError::Invalid)?;
        if command.properties.is_empty() && command.metadata.is_none() && command.movement.is_none()
        {
            return Err(MutationError::Invalid);
        }
        if command.properties.len() > 4096 {
            return Err(MutationError::Invalid);
        }
        let metadata = command
            .metadata
            .as_ref()
            .map(encode_metadata)
            .transpose()?
            .flatten();
        transaction::lock_access(c, false).await?;
        locking::definitions(c).await?;
        let (context, now) = transaction::context(c, &self.access, actor).await?;
        let kind = record_kind(command.kind);
        let first = locking::visible(c, &context, now, kind, &command.id).await?;
        authorize_change(
            &context,
            record_class(command.kind),
            Change::Update,
            &first.scope,
            now,
        )
        .map_err(|_| MutationError::Forbidden)?;
        let dependencies = query::dependencies(c, &first)
            .await
            .map_err(|_| MutationError::Unavailable)?;
        let mut identities: BTreeSet<_> = dependencies.into_iter().collect();
        identities.insert((kind, command.id.clone()));
        for value in command
            .properties
            .values()
            .flatten()
            .flat_map(|p| &p.values)
        {
            if let ScalarValue::Object(id) = value {
                identities.insert((RecordKind::Objects, id.clone()));
            }
        }
        let heads = locking::records(
            c,
            &context,
            now,
            &identities,
            &BTreeSet::from([(kind, command.id.clone())]),
        )
        .await?;
        let head = heads
            .into_iter()
            .find(|h| h.kind == kind && h.id == command.id)
            .ok_or(MutationError::Changed)?;
        if head != first {
            return Err(MutationError::Changed);
        }
        // A property/reference change between discovery and the row locks must
        // not leave a newly introduced dependency outside the retained locks.
        if query::dependencies(c, &head)
            .await
            .map_err(|_| MutationError::Unavailable)?
            .iter()
            .any(|dependency| !identities.contains(dependency))
        {
            return Err(MutationError::Changed);
        }
        let current = read(c, &head).await?;
        if command.expected_revision.is_empty() || command.expected_revision.len() > 256 {
            return Err(MutationError::Precondition);
        }
        let canonical = self
            .reader
            .transaction_record(c, actor, kind, &command.id)
            .await
            .map_err(|e| match e {
                crate::openbis_7_0::records::ReadError::NotFound => MutationError::NotFound,
                _ => MutationError::Unavailable,
            })?;
        if canonical.revision() != command.expected_revision {
            return Err(MutationError::Precondition);
        }
        check_lifecycle(c, &head).await?;
        let movement = match &command.movement {
            Some(destination) => Some(
                movement::Plan::prepare_in(c, &context, now, &head, destination, &self.rules)
                    .await?,
            ),
            None => None,
        };
        let type_code = head
            .type_code
            .as_deref()
            .ok_or(MutationError::Unsupported)?;
        if query::definition_bytes(c, kind, type_code)
            .await
            .map_err(|_| MutationError::Unavailable)?
            > 8_388_608
        {
            return Err(MutationError::Invalid);
        }
        let definition = entity_type_in(c, command.kind, type_code)
            .await
            .map_err(|_| MutationError::Unavailable)?
            .ok_or(MutationError::Unsupported)?;
        locking::uniqueness(c, &definition.entity).await?;
        let previous = record_properties(&current)?;
        let mut proposed = previous.clone();
        for (code, value) in &command.properties {
            match value {
                Some(value) => {
                    proposed.insert(code.clone(), value.clone());
                }
                None => {
                    proposed.remove(code);
                }
            }
        }
        let referenced_scopes = patched_reference_scopes(previous, &command.properties);
        let validated = behaviors::validate_in(
            c,
            &self.access,
            ValidationRequest {
                supplied: Some(&command.properties.keys().cloned().collect()),
                actor,
                now,
                kind: command.kind,
                type_code,
                values: &proposed,
                previous: Some((head.technical_id, previous)),
            },
        )
        .await?;
        let properties = PropertyPlan::prepare_in(
            c,
            PropertyRequest {
                kind: command.kind,
                type_code,
                owner: head.technical_id,
                actor: actor_key,
                validated: &validated,
                supplied: &command.properties.keys().cloned().collect(),
            },
        )
        .await?;
        let allocations = properties.allocated_ids();
        let mut scopes = vec![query_resource(kind), record_resource(kind, &command.id)];
        if !referenced_scopes.is_empty() {
            scopes.push(query_resource(RecordKind::Objects));
            scopes.extend(referenced_scopes);
        } else if movement.is_none()
            && command.metadata.is_none()
            && command.properties.len() == 1
            && let Some(code) = command.properties.keys().next()
            && (1..=512).contains(&code.len())
        {
            // Only explicitly supplied assignments are written. A scalar
            // edit cannot change other predicates, placement or visibility.
            // Keep the normal record and class barriers for all other readers.
            scopes.push(format!("search:property:{code}"));
        }
        if let Some(movement) = &movement {
            scopes.extend(movement.publication_scopes());
        }
        scopes.sort();
        scopes.dedup();
        let seal = TransactionSeal::capture(c).await?;
        Ok(PlannedResearch {
            command,
            actor: actor.into(),
            actor_key,
            head,
            properties,
            normalized: validated.values().clone(),
            definition_revision: validated.definition_revision().into(),
            metadata,
            movement,
            allocations,
            scopes,
            seal,
            applied_revision: None,
            applied: false,
        })
    }
}
impl PlannedResearch {
    pub(super) fn reference_key(&self, assignment: i64, target: i64) -> Result<i64, MutationError> {
        self.properties.reference_key(assignment, target)
    }
    pub fn id(&self) -> &str {
        &self.command.id
    }
    pub fn kind(&self) -> RecordKind {
        self.head.kind
    }
    pub fn allocated_ids(&self) -> &[String] {
        &self.allocations
    }
    pub fn publication_scopes(&self) -> &[String] {
        &self.scopes
    }
    pub async fn apply_in(&mut self, c: &mut PgConnection) -> Result<(), MutationError> {
        self.seal.check(c).await?;
        if self.applied {
            return Err(MutationError::Changed);
        }
        self.applied = true;
        self.properties.apply_in(c).await?;
        let moved = match &mut self.movement {
            Some(movement) => movement.apply_in(c, self.actor_key).await?,
            None => false,
        };
        let query = sqlx::AssertSqlSafe(format!(
            "UPDATE {} SET version=CASE WHEN $5 OR ($3 AND meta_data IS DISTINCT FROM $4::text::jsonb) THEN version+1 ELSE version END,meta_data=CASE WHEN $3 THEN $4::text::jsonb ELSE meta_data END,pers_id_modifier=$2,modification_timestamp=current_timestamp WHERE id=$1",
            locking::table(self.kind())
        ));
        if sqlx::query(query)
            .bind(self.head.technical_id)
            .bind(self.actor_key)
            .bind(self.command.metadata.is_some())
            .bind(&self.metadata)
            .bind(moved)
            .execute(&mut *c)
            .await
            .map_err(database_error)?
            .rows_affected()
            != 1
        {
            return Err(MutationError::Changed);
        }
        if let Some(movement) = &mut self.movement {
            movement.capture_in(c).await?;
        }
        let head = query::head(c, self.kind(), self.id())
            .await
            .map_err(|_| MutationError::Unavailable)?
            .ok_or(MutationError::Changed)?;
        self.applied_revision = Some(read(c, &head).await?.revision().into());
        Ok(())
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
        let head = locking::visible(c, &context, now, self.kind(), self.id()).await?;
        if let Some(movement) = &self.movement {
            movement
                .recheck_in(c, &context, now, access, &self.actor)
                .await?;
        } else if head != self.head {
            return Err(MutationError::Changed);
        }
        authorize_change(
            &context,
            record_class(self.command.kind),
            Change::Update,
            &self.head.scope,
            now,
        )
        .map_err(|_| MutationError::Forbidden)?;
        authorize_change(
            &context,
            record_class(self.command.kind),
            Change::Update,
            &head.scope,
            now,
        )
        .map_err(|_| MutationError::Forbidden)?;
        check_lifecycle(c, &head).await?;
        let current = read(c, &head).await?;
        if Some(current.revision()) != self.applied_revision.as_deref() {
            return Err(MutationError::Changed);
        }
        let values = record_properties(&current)?;
        let validated = behaviors::validate_in(
            c,
            access,
            ValidationRequest {
                supplied: Some(&self.command.properties.keys().cloned().collect()),
                actor: &self.actor,
                now,
                kind: self.command.kind,
                type_code: head
                    .type_code
                    .as_deref()
                    .ok_or(MutationError::Unsupported)?,
                values,
                previous: Some((head.technical_id, values)),
            },
        )
        .await?;
        if validated.definition_revision() != self.definition_revision
            || comparable(validated.values()) != comparable(&self.normalized)
        {
            return Err(MutationError::Changed);
        }
        Ok(())
    }
}
fn comparable(values: &Properties) -> Properties {
    let mut values = values.clone();
    for value in values.values_mut() {
        if value.multiplicity == Multiplicity::UnorderedSet {
            value.values.sort();
        }
    }
    values
}
// Incoming-reference revisions include the native property row. Only supplied
// assignments rewrite rows, including unsets and explicitly repeated values.
// Keep all dependencies locked and validated independently of publication.
fn patched_reference_scopes(previous: &Properties, patch: &PropertyPatch) -> BTreeSet<String> {
    reference_scopes(
        patch
            .iter()
            .flat_map(|(code, value)| previous.get(code).into_iter().chain(value.as_ref())),
    )
    .collect()
}
fn reference_scopes<'a>(
    values: impl Iterator<Item = &'a PropertyValue> + 'a,
) -> impl Iterator<Item = String> + 'a {
    values
        .flat_map(|property| &property.values)
        .filter_map(|value| match value {
            ScalarValue::Object(id) => Some(record_resource(RecordKind::Objects, id)),
            _ => None,
        })
}
pub(super) fn record_properties(record: &CanonicalRecord) -> Result<&Properties, MutationError> {
    match record {
        CanonicalRecord::Collection(r) => Ok(&r.entity.properties),
        CanonicalRecord::Object(r) => Ok(&r.entity.properties),
        CanonicalRecord::Dataset(r) => Ok(&r.entity.properties),
        _ => Err(MutationError::Unsupported),
    }
}
pub(super) async fn read(
    c: &mut PgConnection,
    head: &query::Head,
) -> Result<CanonicalRecord, MutationError> {
    let bytes = query::native_bytes(c, head)
        .await
        .map_err(|_| MutationError::Unavailable)?;
    if bytes > 8_388_608 {
        return Err(MutationError::Invalid);
    }
    query::record(c, head)
        .await
        .map_err(|_| MutationError::Unavailable)
}
async fn check_lifecycle(c: &mut PgConnection, head: &query::Head) -> Result<(), MutationError> {
    let deleted = if head.kind == RecordKind::Projects {
        "false"
    } else {
        "del_id IS NOT NULL"
    };
    let row = sqlx::query(sqlx::AssertSqlSafe(format!(
        "SELECT frozen,{deleted} AS deleted FROM {} WHERE id=$1",
        locking::table(head.kind)
    )))
    .bind(head.technical_id)
    .fetch_one(c)
    .await
    .map_err(database_error)?;
    if row.get::<bool, _>("deleted") {
        return Err(MutationError::NotFound);
    }
    if row.get::<bool, _>("frozen") {
        return Err(MutationError::Protected);
    }
    Ok(())
}
fn record_kind(kind: EntityKind) -> RecordKind {
    match kind {
        EntityKind::Collection => RecordKind::Collections,
        EntityKind::Object => RecordKind::Objects,
        EntityKind::Dataset => RecordKind::Datasets,
    }
}
pub(super) fn record_class(kind: EntityKind) -> RecordClass {
    match kind {
        EntityKind::Collection => RecordClass::Collection,
        EntityKind::Object => RecordClass::Object,
        EntityKind::Dataset => RecordClass::Dataset,
    }
}
fn encode_metadata(metadata: &Metadata) -> Result<Option<String>, MutationError> {
    if metadata.len() > 4096
        || metadata
            .iter()
            .any(|(k, v)| k.contains('\0') || v.contains('\0'))
    {
        return Err(MutationError::Invalid);
    }
    if metadata.is_empty() {
        return Ok(None);
    }
    let encoded = serde_json::to_string(metadata).map_err(|_| MutationError::Invalid)?;
    if encoded.len() > 1_048_576 {
        return Err(MutationError::Invalid);
    }
    Ok(Some(encoded))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_rewritten_reference_rows_publish_incoming_changes() {
        let reference = |id: &str| PropertyValue {
            native_datatype: "SAMPLE".into(),
            multiplicity: Multiplicity::Single,
            values: vec![ScalarValue::Object(id.into())],
        };
        let previous = Properties::from([
            ("LINK".into(), reference("old")),
            ("OTHER".into(), reference("untouched")),
        ]);
        let scopes = |patch| patched_reference_scopes(&previous, &patch);
        let resource = |id| record_resource(RecordKind::Objects, id);
        let notes = PropertyValue {
            native_datatype: "MULTILINE_VARCHAR".into(),
            multiplicity: Multiplicity::Single,
            values: vec![ScalarValue::MultilineText("changed".into())],
        };
        assert!(scopes(PropertyPatch::from([("NOTES".into(), Some(notes))])).is_empty());
        for (code, value, expected) in [
            ("NEW", Some(reference("new")), vec!["new"]),
            ("LINK", Some(reference("new")), vec!["old", "new"]),
            ("LINK", Some(reference("old")), vec!["old"]),
            ("LINK", None, vec!["old"]),
        ] {
            assert_eq!(
                scopes(PropertyPatch::from([(code.into(), value)])),
                expected.into_iter().map(resource).collect()
            );
        }
    }
}
