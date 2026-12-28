//! Low-level property storage for trusted native mutation services. Callers must
//! retain owner/access/definition/reference locks, validate the complete proposed
//! property map and persist this plan's allocations before applying it. This
//! component neither authorizes a record mutation nor commits a transaction.
mod values;
use super::{
    MutationError, database_error,
    identifiers::{NativeSequence, SequencePreview, preview_sequence_in},
    property_rows::{ExistingRow, RowChoice, RowMode, plan_rows},
    transaction::TransactionSeal,
};
use crate::openbis_7_0::{behaviors::ValidatedProperties, definitions::entity_type_in};
use openmis_domain::metadata::definitions::EntityKind;
use sqlx::{PgConnection, Row};
use std::collections::{BTreeMap, BTreeSet};
use values::StoredValue;

#[derive(Clone, Copy)]
struct Tables {
    properties: &'static str,
    owner: &'static str,
    assignment: &'static str,
    sequence: NativeSequence,
}
impl Tables {
    fn for_kind(kind: EntityKind) -> Self {
        match kind {
            EntityKind::Object => Self {
                properties: "sample_properties",
                owner: "samp_id",
                assignment: "stpt_id",
                sequence: NativeSequence::ObjectProperty,
            },
            EntityKind::Collection => Self {
                properties: "experiment_properties",
                owner: "expe_id",
                assignment: "etpt_id",
                sequence: NativeSequence::CollectionProperty,
            },
            EntityKind::Dataset => Self {
                properties: "data_set_properties",
                owner: "ds_id",
                assignment: "dstpt_id",
                sequence: NativeSequence::DatasetProperty,
            },
        }
    }
}
struct Change {
    key: Option<i64>,
    assignment: i64,
    unique: bool,
    value: StoredValue,
}
pub struct PropertyPlan {
    tables: Tables,
    owner: i64,
    actor: i64,
    changes: Vec<Change>,
    removed: Vec<i64>,
    snapshot: Vec<(i64, String)>,
    sequence: Option<SequencePreview>,
    allocated: Vec<i64>,
    seal: TransactionSeal,
    applied: bool,
}
pub struct PropertyRequest<'a> {
    pub kind: EntityKind,
    pub type_code: &'a str,
    pub owner: i64,
    pub actor: i64,
    pub validated: &'a ValidatedProperties,
    /// Only explicitly supplied keys, including requested unsets. Untouched
    /// multivalues must not be rewritten from the reader's canonical ordering.
    pub supplied: &'a BTreeSet<String>,
}

impl PropertyPlan {
    pub async fn prepare_in(
        connection: &mut PgConnection,
        request: PropertyRequest<'_>,
    ) -> Result<Self, MutationError> {
        if request.owner <= 0 || request.actor <= 0 || request.supplied.len() > 4096 {
            return Err(MutationError::Invalid);
        }
        let definition = entity_type_in(connection, request.kind, request.type_code)
            .await
            .map_err(|_| MutationError::Unavailable)?
            .ok_or(MutationError::Unsupported)?;
        if definition.entity.revision != request.validated.definition_revision() {
            return Err(MutationError::Changed);
        }
        let tables = Tables::for_kind(request.kind);
        let query = sqlx::AssertSqlSafe(format!(
            "SELECT id,{} AS assignment,samp_prop_id,encode(sha256(convert_to(jsonb_build_array(to_jsonb(p),p.json_value::text)::text,'UTF8')),'hex') AS revision FROM {} p WHERE {}=$1 ORDER BY id LIMIT 4097",
            tables.assignment, tables.properties, tables.owner
        ));
        let rows = sqlx::query(query)
            .bind(request.owner)
            .fetch_all(&mut *connection)
            .await
            .map_err(database_error)?;
        if rows.len() > 4096 {
            return Err(MutationError::Invalid);
        }
        let mut existing: BTreeMap<i64, Vec<ExistingRow>> = BTreeMap::new();
        let snapshot = rows
            .iter()
            .map(|r| (r.get("id"), r.get("revision")))
            .collect();
        for row in rows {
            existing
                .entry(row.get("assignment"))
                .or_default()
                .push(ExistingRow {
                    key: row.get("id"),
                    reference: row.get("samp_prop_id"),
                });
        }
        let mut changes = Vec::new();
        let mut removed = Vec::new();
        for code in request.supplied {
            let assignment = definition
                .entity
                .assignments
                .iter()
                .find(|a| &a.definition.code == code)
                .ok_or(MutationError::Invalid)?;
            let proposed = if let Some(value) = request.validated.values().get(code) {
                StoredValue::encode_in(connection, value).await?
            } else {
                vec![]
            };
            let old = existing
                .get(&assignment.id)
                .map(Vec::as_slice)
                .unwrap_or_default();
            let references: Vec<_> = proposed.iter().map(|v| v.reference).collect();
            let mode = if assignment.definition.datatype == "SAMPLE" {
                RowMode::SampleReference
            } else {
                RowMode::Positional
            };
            let plan = plan_rows(mode, old, &references)?;
            removed.extend(plan.removed);
            for (choice, value) in plan.rows.into_iter().zip(proposed) {
                changes.push(Change {
                    key: match choice {
                        RowChoice::Reuse(key) => Some(key),
                        RowChoice::Allocate => None,
                    },
                    assignment: assignment.id,
                    unique: assignment.unique,
                    value,
                });
            }
            if changes.len() > 4096 || removed.len() > 4096 {
                return Err(MutationError::Invalid);
            }
        }
        let count = changes.iter().filter(|v| v.key.is_none()).count();
        let sequence = if count == 0 {
            None
        } else {
            Some(preview_sequence_in(connection, tables.sequence, count as u32).await?)
        };
        let allocated = sequence
            .as_ref()
            .map(|s| s.values().to_vec())
            .unwrap_or_default();
        let seal = TransactionSeal::capture(connection).await?;
        Ok(Self {
            tables,
            owner: request.owner,
            actor: request.actor,
            changes,
            removed,
            snapshot,
            sequence,
            allocated,
            seal,
            applied: false,
        })
    }
    pub fn allocated_ids(&self) -> Vec<String> {
        self.allocated
            .iter()
            .map(|key| format!("{}:{key}", self.tables.sequence.name()))
            .collect()
    }

    /// Resolve the planned native reference row without consuming its sequence.
    /// Allocation order is exactly the order used by apply_in.
    pub(super) fn reference_key(&self, assignment: i64, target: i64) -> Result<i64, MutationError> {
        let mut allocated = self.allocated.iter();
        for change in &self.changes {
            let key = match change.key {
                Some(key) => key,
                None => *allocated.next().ok_or(MutationError::Changed)?,
            };
            if change.assignment == assignment && change.value.reference == Some(target) {
                return Ok(key);
            }
        }
        Err(MutationError::Changed)
    }

    pub async fn apply_in(&mut self, connection: &mut PgConnection) -> Result<(), MutationError> {
        self.seal.check(connection).await?;
        if self.applied {
            return Err(MutationError::Changed);
        }
        let query = sqlx::AssertSqlSafe(format!(
            "SELECT id,encode(sha256(convert_to(jsonb_build_array(to_jsonb(p),p.json_value::text)::text,'UTF8')),'hex') FROM {} p WHERE {}=$1 ORDER BY id LIMIT 4097",
            self.tables.properties, self.tables.owner
        ));
        let current: Vec<(i64, String)> = sqlx::query_as(query)
            .bind(self.owner)
            .fetch_all(&mut *connection)
            .await
            .map_err(database_error)?;
        if current != self.snapshot {
            return Err(MutationError::Changed);
        }
        self.applied = true;
        if let Some(sequence) = self.sequence.take() {
            sequence.consume_in(connection).await?;
        }
        let tables = self.tables;
        if !self.removed.is_empty() {
            let query = sqlx::AssertSqlSafe(format!(
                "DELETE FROM {} WHERE {}=$1 AND id=ANY($2)",
                tables.properties, tables.owner
            ));
            let affected = sqlx::query(query)
                .bind(self.owner)
                .bind(&self.removed)
                .execute(&mut *connection)
                .await
                .map_err(database_error)?
                .rows_affected();
            if affected != self.removed.len() as u64 {
                return Err(MutationError::Changed);
            }
        }
        let mut allocations = self.allocated.iter();
        for change in &self.changes {
            if let Some(key) = change.key {
                let query = sqlx::AssertSqlSafe(format!(
                    "UPDATE {} SET is_unique=$4,value=$5,samp_prop_id=$6,cvte_id=$7,json_value=$8::text::json,integer_array_value=$9::text[]::bigint[],real_array_value=$10::text[]::double precision[],string_array_value=$11::text[],timestamp_array_value=$12::text[]::timestamptz[],modification_timestamp=current_timestamp WHERE id=$1 AND {}=$2 AND {}=$3 AND ROW(is_unique,value,samp_prop_id,cvte_id,json_value::text,integer_array_value::bigint[],real_array_value::double precision[],string_array_value::text[],timestamp_array_value::timestamptz[]) IS DISTINCT FROM ROW($4,$5,$6,$7,$8::text,$9::text[]::bigint[],$10::text[]::double precision[],$11::text[],$12::text[]::timestamptz[])",
                    tables.properties, tables.owner, tables.assignment
                ));
                let query = sqlx::query(query)
                    .bind(key)
                    .bind(self.owner)
                    .bind(change.assignment)
                    .bind(change.unique);
                change
                    .value
                    .bind(query)
                    .execute(&mut *connection)
                    .await
                    .map_err(database_error)?;
            } else {
                let key = allocations.next().ok_or(MutationError::Changed)?;
                let query = sqlx::AssertSqlSafe(format!(
                    "INSERT INTO {} (id,{},{},pers_id_author,pers_id_registerer,is_unique,value,samp_prop_id,cvte_id,json_value,integer_array_value,real_array_value,string_array_value,timestamp_array_value) VALUES($1,$2,$3,$4,$4,$5,$6,$7,$8,$9::text::json,$10::text[]::bigint[],$11::text[]::double precision[],$12::text[],$13::text[]::timestamptz[])",
                    tables.properties, tables.owner, tables.assignment
                ));
                let query = sqlx::query(query)
                    .bind(key)
                    .bind(self.owner)
                    .bind(change.assignment)
                    .bind(self.actor)
                    .bind(change.unique);
                change
                    .value
                    .bind(query)
                    .execute(&mut *connection)
                    .await
                    .map_err(database_error)?;
            }
        }
        if allocations.next().is_some() {
            return Err(MutationError::Changed);
        }
        Ok(())
    }
}
