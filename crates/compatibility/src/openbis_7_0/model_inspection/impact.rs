//! Counts include trash so restoration cannot reveal an invalidated record.
use super::{
    snapshot::{self, Cell},
    *,
};
use crate::openbis_7_0::records::RecordKind;
use openmis_domain::metadata::preview::DefinitionKind;

#[derive(Default)]
pub(super) struct Counts {
    pub records: u64,
    pub present: u64,
    pub missing: u64,
    pub references: u64,
}
struct Tables {
    records: &'static str,
    types: &'static str,
    values: &'static str,
    assignments: &'static str,
    type_fk: &'static str,
    assignment_fk: &'static str,
    owner_fk: &'static str,
}
fn tables(kind: RecordKind) -> Result<Tables, ReadError> {
    Ok(match kind {
        RecordKind::Objects => Tables {
            records: "samples_all",
            types: "sample_types",
            values: "sample_properties",
            assignments: "sample_type_property_types",
            type_fk: "saty_id",
            assignment_fk: "stpt_id",
            owner_fk: "samp_id",
        },
        RecordKind::Collections => Tables {
            records: "experiments_all",
            types: "experiment_types",
            values: "experiment_properties",
            assignments: "experiment_type_property_types",
            type_fk: "exty_id",
            assignment_fk: "etpt_id",
            owner_fk: "expe_id",
        },
        RecordKind::Datasets => Tables {
            records: "data_all",
            types: "data_set_types",
            values: "data_set_properties",
            assignments: "data_set_type_property_types",
            type_fk: "dsty_id",
            assignment_fk: "dstpt_id",
            owner_fk: "ds_id",
        },
        _ => return Err(ReadError::Invalid),
    })
}
async fn count(
    connection: &mut PgConnection,
    sql: String,
    id: Option<i64>,
) -> Result<u64, ReadError> {
    let value: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
        .bind(id)
        .fetch_one(connection)
        .await
        .map_err(|_| ReadError::Unavailable)?;
    u64::try_from(value).map_err(|_| ReadError::Unavailable)
}
pub(super) async fn counts(
    connection: &mut PgConnection,
    key: &DefinitionKey,
    cell: &Cell,
    removal: bool,
) -> Result<Counts, ReadError> {
    let mut result = Counts::default();
    if matches!(
        key.kind,
        DefinitionKind::Object
            | DefinitionKind::Collection
            | DefinitionKind::Dataset
            | DefinitionKind::Assignment
    ) {
        let t = tables(snapshot::type_kind(key)?.0)?;
        let parent = if key.kind == DefinitionKind::Assignment {
            cell.parent_id
        } else {
            cell.id
        };
        if parent.is_some() {
            result.records = count(
                connection,
                format!("SELECT count(*) FROM {} WHERE {}=$1", t.records, t.type_fk),
                parent,
            )
            .await?;
            result.present = if key.kind == DefinitionKind::Assignment {
                // Verify owner/type consistency as well as counting distinct set-valued owners.
                let wrong=count(connection,format!("SELECT count(*) FROM {} p LEFT JOIN {} r ON r.id=p.{} JOIN {} a ON a.id=p.{} WHERE a.id=$1 AND (r.id IS NULL OR r.{}<>a.{})",t.values,t.records,t.owner_fk,t.assignments,t.assignment_fk,t.type_fk,t.type_fk),cell.id).await?;
                if wrong != 0 {
                    return Err(ReadError::Unavailable);
                }
                count(
                    connection,
                    format!(
                        "SELECT count(DISTINCT {}) FROM {} WHERE {}=$1",
                        t.owner_fk, t.values, t.assignment_fk
                    ),
                    cell.id,
                )
                .await?
            } else {
                result.records
            };
        }
    } else if cell.id.is_some() {
        for kind in [
            RecordKind::Objects,
            RecordKind::Collections,
            RecordKind::Datasets,
        ] {
            let t = tables(kind)?;
            let predicate = match key.kind {
                DefinitionKind::Property => "a.prty_id=$1",
                DefinitionKind::Vocabulary => {
                    "a.prty_id IN (SELECT id FROM property_types WHERE covo_id=$1)"
                }
                DefinitionKind::Term => "p.cvte_id=$1",
                DefinitionKind::Behavior => "a.script_id=$1",
                _ => return Err(ReadError::Invalid),
            };
            let present = if kind == RecordKind::Datasets
                && matches!(key.kind, DefinitionKind::Term | DefinitionKind::Vocabulary)
            {
                let target = if key.kind == DefinitionKind::Term {
                    "term.id=$1"
                } else {
                    "term.covo_id=$1"
                };
                // Storage-format/device terms also affect datasets. A dataset
                // using a term in both metadata and storage is counted once.
                count(connection,format!("SELECT count(*) FROM (SELECT p.ds_id FROM data_set_properties p JOIN data_set_type_property_types a ON a.id=p.dstpt_id WHERE {predicate} UNION SELECT e.id FROM external_data e JOIN controlled_vocabulary_terms term ON term.id IN (e.cvte_id_stor_fmt,e.cvte_id_store) WHERE {target}) affected"),cell.id).await?
            } else {
                count(connection,format!("SELECT count(DISTINCT p.{}) FROM {} p JOIN {} a ON a.id=p.{} WHERE {predicate}",t.owner_fk,t.values,t.assignments,t.assignment_fk),cell.id).await?
            };
            result.present = result
                .present
                .checked_add(present)
                .ok_or(ReadError::Capacity)?;
            let records = if key.kind == DefinitionKind::Property {
                count(connection,format!("SELECT count(*) FROM {} r WHERE EXISTS(SELECT 1 FROM {} a WHERE a.{}=r.{} AND a.prty_id=$1)",t.records,t.assignments,t.type_fk,t.type_fk),cell.id).await?
            } else if key.kind == DefinitionKind::Behavior {
                count(connection,format!("SELECT count(*) FROM {} r JOIN {} ty ON ty.id=r.{} WHERE ty.validation_script_id=$1 OR EXISTS(SELECT 1 FROM {} a WHERE a.{}=r.{} AND a.script_id=$1)",t.records,t.types,t.type_fk,t.assignments,t.type_fk,t.type_fk),cell.id).await?
            } else {
                present
            };
            result.records = result
                .records
                .checked_add(records)
                .ok_or(ReadError::Capacity)?;
        }
    }
    result.missing = result
        .records
        .checked_sub(result.present)
        .ok_or(ReadError::Unavailable)?;
    if removal && let Some(id) = cell.id {
        result.references = references(connection, key, id).await?;
    }
    Ok(result)
}

/// Count every native FK, including external-data storage terms and semantic
/// annotations. Catalog-quoted identifiers cannot become client-supplied SQL.
async fn references(
    connection: &mut PgConnection,
    key: &DefinitionKey,
    id: i64,
) -> Result<u64, ReadError> {
    let table = match key.kind {
        DefinitionKind::Object => "sample_types",
        DefinitionKind::Collection => "experiment_types",
        DefinitionKind::Dataset => "data_set_types",
        DefinitionKind::Property => "property_types",
        DefinitionKind::Vocabulary => "controlled_vocabularies",
        DefinitionKind::Term => "controlled_vocabulary_terms",
        DefinitionKind::Behavior => "scripts",
        DefinitionKind::Assignment => tables(snapshot::type_kind(key)?.0)?.assignments,
    };
    let rows:Vec<(String,String,bool)>=sqlx::query_as("SELECT format('%I.%I',n.nspname,t.relname),quote_ident(a.attname),target.attname='id' FROM pg_constraint c JOIN pg_class t ON t.oid=c.conrelid JOIN pg_namespace n ON n.oid=t.relnamespace JOIN pg_attribute a ON a.attrelid=t.oid AND a.attnum=c.conkey[1] JOIN pg_attribute target ON target.attrelid=c.confrelid AND target.attnum=c.confkey[1] WHERE c.contype='f' AND c.confrelid=to_regclass('public.'||$1) ORDER BY c.oid LIMIT 1025")
        .bind(table).fetch_all(&mut *connection).await.map_err(|_|ReadError::Unavailable)?;
    if rows.len() > 1024 {
        return Err(ReadError::Capacity);
    }
    let mut total = 0u64;
    for (table, column, supported) in rows {
        if !supported {
            return Err(ReadError::Unavailable);
        }
        total = total
            .checked_add(
                count(
                    connection,
                    format!("SELECT count(*) FROM {table} WHERE {column}=$1"),
                    Some(id),
                )
                .await?,
            )
            .ok_or(ReadError::Capacity)?;
    }
    Ok(total)
}

pub(super) async fn validate(
    connection: &mut PgConnection,
    key: &DefinitionKey,
    cell: &Cell,
    requested: Option<&TargetDefinition>,
    counts: &Counts,
) -> Result<(u64, bool), ReadError> {
    let Some(after) = requested else {
        return Ok((0, true));
    };
    let before = cell.current.as_ref();
    // Unknown scripts must never be treated as safe because no record happens
    // to use them yet. Script installation is not an executable-source path.
    if key.kind == DefinitionKind::Behavior {
        return Ok((0, before == Some(after)));
    }
    if counts.records == 0 {
        return Ok((0, true));
    }
    if before.and_then(|d| d.constraints.behavior_digest.as_ref())
        != after.constraints.behavior_digest.as_ref()
    {
        // Attaching/changing a rule needs an independently verified complete
        // record validation pass. Until available, retain a visible blocker.
        return Ok((0, false));
    }
    if key.kind == DefinitionKind::Assignment
        && after.native.get("unique") == Some(&serde_json::Value::Bool(true))
        && before.is_none_or(|d| d.native.get("unique") != Some(&serde_json::Value::Bool(true)))
    {
        let datatype = after
            .constraints
            .datatype
            .as_deref()
            .ok_or(ReadError::Invalid)?;
        if datatype.starts_with("ARRAY_")
            || datatype == "JSON"
            || after.constraints.multiple == Some(true)
        {
            return Ok((0, false));
        }
        let column = match datatype {
            "SAMPLE" => "samp_prop_id",
            "CONTROLLEDVOCABULARY" => "cvte_id",
            _ => "value",
        };
        let t = tables(snapshot::type_kind(key)?.0)?;
        let invalid=count(connection,format!("SELECT count(DISTINCT {}) FROM {} WHERE {}=$1 AND {} IN (SELECT {} FROM {} WHERE {}=$1 GROUP BY {} HAVING count(DISTINCT {})>1)",t.owner_fk,t.values,t.assignment_fk,column,column,t.values,t.assignment_fk,column,t.owner_fk),cell.id).await?;
        return Ok((invalid, true));
    }
    Ok((0, true))
}
