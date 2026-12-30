//! Verified schema-213 rules. The caller must lock the current record, identity,
//! definitions and conflicts and repeat these checks before the durable decision.
//! Successful validation is not write ownership, authorization or an ID reservation.
use super::{access::AccessDirectory, definitions::entity_type_in};
use openmis_domain::{
    authorization::{Action, Resource, authorize, authorize_definition},
    entities::values::{Properties, ScalarValue},
    metadata::{
        definitions::{EntityKind, PropertyAssignment},
        validation::{Reason, ValidationError, validate_shape_with_capabilities},
    },
};
use sqlx::{PgConnection, Row};
use std::collections::BTreeSet;
mod normalization;
pub use normalization::normalize_value;

/// Selected from the inspected native installation configuration, never guessed
/// from the type's prefix. Other generation modes require separate evidence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodeGeneration {
    ContinuousByPrefix,
    Unverified,
}

/// A read-only candidate for the verified create-continuous-sample-codes mode.
/// Allocation (T042) must serialize this read with insertion and persist the
/// chosen identity in operation intent. This function neither reserves a code
/// nor consumes a native sequence, and must not be used as an allocator by itself.
pub async fn generated_code_candidate_in(
    connection: &mut PgConnection,
    type_code: &str,
    mode: CodeGeneration,
) -> Result<String, ValidationError> {
    if mode != CodeGeneration::ContinuousByPrefix {
        return Err(error(Reason::UnverifiedBehavior));
    }
    let definition = entity_type_in(connection, EntityKind::Object, type_code)
        .await
        .map_err(|_| error(Reason::Unavailable))?
        .ok_or_else(|| error(Reason::ReferenceUnavailable))?
        .entity;
    if definition.internal {
        return Err(error(Reason::Protected));
    }
    let options = definition
        .object_options
        .ok_or_else(|| error(Reason::UnverifiedBehavior))?;
    let prefix = options.generated_code_prefix;
    if !options.auto_generated_code
        || prefix.is_empty()
        || prefix.len() > 80
        || !prefix
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
    {
        // Native SIMILAR TO treats pattern characters in a prefix as syntax.
        // Do not silently substitute escaped or case-folded behavior.
        return Err(error(Reason::UnverifiedBehavior));
    }
    let maximum:Option<i32>=sqlx::query_scalar("SELECT max(substr(code,length($1)+1)::int) FROM samples_all WHERE UPPER(code) SIMILAR TO UPPER($1)||'[1234567890]+'")
        .bind(&prefix).fetch_one(connection).await.map_err(|_|error(Reason::Unavailable))?;
    let next = maximum
        .unwrap_or(0)
        .checked_add(1)
        .ok_or_else(|| error(Reason::InvalidValue))?;
    Ok(format!("{prefix}{next}"))
}

#[derive(Clone, Copy)]
pub struct ValidationRequest<'a> {
    pub actor: &'a str,
    pub now: i64,
    pub kind: EntityKind,
    pub type_code: &'a str,
    pub values: &'a Properties,
    /// Current record identity and complete values from the same locked native
    /// transaction. Never accept this data from a client or a cached snapshot.
    pub previous: Option<(i64, &'a Properties)>,
    /// Property keys explicitly supplied by this mutation. Absence means all
    /// values are supplied. A retained reference to a trashed object is allowed
    /// only when this set excludes its property and the locked prior value is
    /// exactly unchanged; this does not relax access or reference-type checks.
    pub supplied: Option<&'a BTreeSet<String>>,
}
#[derive(Debug)]
pub struct ValidatedProperties {
    values: Properties,
    definition_revision: String,
}
impl ValidatedProperties {
    pub fn values(&self) -> &Properties {
        &self.values
    }
    pub fn definition_revision(&self) -> &str {
        &self.definition_revision
    }
}
fn error(reason: Reason) -> ValidationError {
    ValidationError::new(reason)
}

pub async fn validate_in(
    connection: &mut PgConnection,
    directory: &AccessDirectory,
    request: ValidationRequest<'_>,
) -> Result<ValidatedProperties, ValidationError> {
    let access = directory
        .current_in(connection, request.actor)
        .await
        .map_err(|_| error(Reason::Unavailable))?
        .ok_or_else(|| error(Reason::ReferenceUnavailable))?;
    let definition = entity_type_in(connection, request.kind, request.type_code)
        .await
        .map_err(|_| error(Reason::Unavailable))?
        .ok_or_else(|| error(Reason::ReferenceUnavailable))?
        .entity;
    authorize_definition(&access, Action::Read, definition.internal, request.now)
        .map_err(|_| error(Reason::ReferenceUnavailable))?;
    validate_shape_with_capabilities(
        &definition,
        request.values,
        request.previous.map(|(_, v)| v),
        |requirement| super::bam_behaviors::supports_requirement(&definition, requirement),
    )?;
    let mut bytes = 0_usize;
    for item in request.values.values().flat_map(|v| &v.values) {
        let size = scalar_bytes(item);
        bytes = bytes
            .checked_add(size)
            .ok_or_else(|| error(Reason::Budget))?;
        if size > 1_048_576 || bytes > 8_388_608 {
            return Err(error(Reason::Budget));
        }
    }
    let mut values = request.values.clone();
    for assignment in &definition.assignments {
        let code = &assignment.definition.code;
        let Some(value) = values.get_mut(code) else {
            continue;
        };
        for item in &mut value.values {
            *item = normalization::normalize_scalar(&value.native_datatype, item)
                .map_err(|e| e.at(code))?;
            let mut reference = None;
            match item {
                ScalarValue::Object(id) => {
                    // Reference validation needs no property values. Check the
                    // scope before unrelated malformed/unsupported target data
                    // can turn a nondisclosing denial into a distinct error.
                    let target=sqlx::query("SELECT s.id,s.space_id::text,s.proj_id::text,t.code,t.is_managed_internally,s.del_id,s.expe_id,p.space_id::text AS project_space,e.proj_id::text AS collection_project FROM samples_all s JOIN sample_types t ON t.id=s.saty_id LEFT JOIN projects p ON p.id=s.proj_id LEFT JOIN experiments_all e ON e.id=s.expe_id WHERE s.perm_id=$1")
                        .bind(&*id).fetch_optional(&mut *connection).await.map_err(|_|error(Reason::Unavailable))?
                        .ok_or_else(||error(Reason::ReferenceUnavailable).at(code))?;
                    let scope = Resource {
                        space_id: target.get("space_id"),
                        project_id: target.get("proj_id"),
                        is_internal: target.get("is_managed_internally"),
                    };
                    if authorize(&access, Action::Read, &scope, request.now).is_err()
                        || (target.get::<Option<i64>, _>("del_id").is_some()
                            && !(request.supplied.is_some_and(|s| !s.contains(code))
                                && request.previous.is_some_and(|(_, old)| {
                                    old.get(code) == request.values.get(code)
                                })))
                        || (scope.project_id.is_some()
                            && target.get::<Option<String>, _>("project_space") != scope.space_id)
                        || (target.get::<Option<i64>, _>("expe_id").is_some()
                            && target.get::<Option<String>, _>("collection_project")
                                != scope.project_id)
                        || assignment
                            .definition
                            .reference_type_code
                            .as_ref()
                            .is_some_and(|t| t != target.get::<&str, _>("code"))
                    {
                        return Err(error(Reason::ReferenceUnavailable).at(code));
                    }
                    reference = Some(target.get("id"));
                }
                ScalarValue::Vocabulary {
                    vocabulary_code,
                    term_code,
                } => {
                    if assignment.definition.vocabulary_code.as_deref()
                        != Some(vocabulary_code.as_str())
                    {
                        return Err(error(Reason::ReferenceUnavailable).at(code));
                    }
                    let row=sqlx::query("SELECT t.id,v.is_managed_internally FROM controlled_vocabulary_terms t JOIN controlled_vocabularies v ON v.id=t.covo_id WHERE CASE WHEN v.is_managed_internally THEN '$'||v.code ELSE v.code END=$1 AND t.code=$2")
                        .bind(&*vocabulary_code).bind(&*term_code).fetch_optional(&mut *connection).await
                        .map_err(|_|error(Reason::Unavailable))?.ok_or_else(||error(Reason::ReferenceUnavailable).at(code))?;
                    authorize_definition(
                        &access,
                        Action::Read,
                        row.get("is_managed_internally"),
                        request.now,
                    )
                    .map_err(|_| error(Reason::ReferenceUnavailable).at(code))?;
                    reference = Some(row.get::<i64, _>("id"));
                }
                _ => {}
            }
            if assignment.unique {
                unique_in(
                    connection,
                    request.kind,
                    assignment,
                    item,
                    reference,
                    request.previous.map(|(id, _)| id),
                )
                .await
                .map_err(|e| e.at(code))?;
            }
        }
    }
    super::bam_behaviors::validate(&definition, &values)?;
    Ok(ValidatedProperties {
        values,
        definition_revision: definition.revision,
    })
}
fn scalar_bytes(value: &ScalarValue) -> usize {
    use ScalarValue::*;
    match value {
        Null => 0,
        Boolean(_) => 5,
        Text(v) | MultilineText(v) | Integer(v) | Real(v) | Date(v) | Timestamp(v)
        | Hyperlink(v) | Xml(v) | Json(v) | Object(v) => v.len(),
        Vocabulary {
            vocabulary_code,
            term_code,
        } => vocabulary_code.len() + term_code.len(),
    }
}
async fn unique_in(
    connection: &mut PgConnection,
    kind: EntityKind,
    assignment: &PropertyAssignment,
    value: &ScalarValue,
    reference: Option<i64>,
    previous: Option<i64>,
) -> Result<(), ValidationError> {
    let (table, foreign, owner) = match kind {
        EntityKind::Object => ("sample_properties", "stpt_id", "samp_id"),
        EntityKind::Collection => ("experiment_properties", "etpt_id", "expe_id"),
        EntityKind::Dataset => ("data_set_properties", "dstpt_id", "ds_id"),
    };
    let column = match value {
        ScalarValue::Object(_) => "samp_prop_id",
        ScalarValue::Vocabulary { .. } => "cvte_id",
        _ => "value",
    };
    if assignment.definition.datatype.starts_with("ARRAY_")
        || assignment.definition.datatype == "JSON"
    {
        return Err(error(Reason::UnverifiedBehavior));
    }
    let raw = match value {
        ScalarValue::Text(v)
        | ScalarValue::MultilineText(v)
        | ScalarValue::Integer(v)
        | ScalarValue::Real(v)
        | ScalarValue::Date(v)
        | ScalarValue::Timestamp(v)
        | ScalarValue::Hyperlink(v)
        | ScalarValue::Xml(v) => v.clone(),
        ScalarValue::Boolean(v) => v.to_string(),
        ScalarValue::Object(_) | ScalarValue::Vocabulary { .. } => reference
            .ok_or_else(|| error(Reason::ReferenceUnavailable))?
            .to_string(),
        _ => return Err(error(Reason::UnverifiedBehavior)),
    };
    let conflict:bool=sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT EXISTS(SELECT 1 FROM {table} WHERE {foreign}=$1 AND {column}::text=$2 AND ($3::bigint IS NULL OR {owner}<>$3))")))
        .bind(assignment.id).bind(raw).bind(previous).fetch_one(connection).await.map_err(|_|error(Reason::Unavailable))?;
    if conflict {
        Err(error(Reason::UniqueConflict))
    } else {
        Ok(())
    }
}
