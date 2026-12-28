//! Shared schema-213 value storage. The entity reader supplies a stable native
//! snapshot or locked mutation transaction. No absent/unsupported value is dropped.
use super::MappingError;
use openmis_domain::entities::values::{Multiplicity, Properties, PropertyValue, ScalarValue};
use sha2::{Digest, Sha256};
use sqlx::{PgConnection, Row, postgres::PgRow};

pub enum Owner {
    Object,
    Collection,
    Dataset,
}
pub struct Snapshot {
    pub values: Properties,
    pub revision: String,
}

pub fn combine_revision(row: &str, properties: &str) -> String {
    let mut hash = Sha256::new();
    for value in [row, properties] {
        hash.update((value.len() as u64).to_be_bytes());
        hash.update(value);
    }
    format!("{:x}", hash.finalize())
}

pub async fn read(
    connection: &mut PgConnection,
    owner: Owner,
    id: i64,
    expected_type: i64,
) -> Result<Snapshot, MappingError> {
    let (table, foreign, assignments, assignment_id, owner_type) = match owner {
        Owner::Dataset => (
            "data_set_properties",
            "ds_id",
            "data_set_type_property_types",
            "dstpt_id",
            "dsty_id",
        ),
        Owner::Object => (
            "sample_properties",
            "samp_id",
            "sample_type_property_types",
            "stpt_id",
            "saty_id",
        ),
        Owner::Collection => (
            "experiment_properties",
            "expe_id",
            "experiment_type_property_types",
            "etpt_id",
            "exty_id",
        ),
    };
    // Both statements share the caller's snapshot. Bound the total transfer before
    // decoding; per-request record services also enforce their own output budgets.
    let budget=sqlx::query(sqlx::AssertSqlSafe(format!("SELECT count(*)::bigint AS n,coalesce(sum(octet_length(row_to_json(p)::text)),0)::bigint AS bytes FROM {table} p WHERE p.{foreign}=$1")))
        .bind(id).fetch_one(&mut *connection).await.map_err(|_|MappingError::Unavailable)?;
    if budget.get::<i64, _>("n") > 4096 || budget.get::<i64, _>("bytes") > 8_388_608 {
        return Err(MappingError::InvalidBudget);
    }
    let sql = format!(
        r#"SELECT p.*,CASE WHEN pt.is_managed_internally THEN '$'||pt.code ELSE pt.code END AS property_code,dt.code AS datatype,pt.is_multi_value,
        a.{owner_type} AS owner_type,ref.perm_id AS reference,vt.code AS term,CASE WHEN v.is_managed_internally THEN '$'||v.code ELSE v.code END AS vocabulary,
        p.integer_array_value::text[] AS integers,p.real_array_value::text[] AS reals,p.string_array_value::text[] AS strings,
        CASE WHEN p.timestamp_array_value IS NULL THEN NULL ELSE ARRAY(SELECT to_char(t AT TIME ZONE 'UTC','YYYY-MM-DD"T"HH24:MI:SS.US"Z"') FROM unnest(p.timestamp_array_value) t) END AS timestamps,
        CASE WHEN dt.code='TIMESTAMP' THEN to_char(p.value::timestamptz AT TIME ZONE 'UTC','YYYY-MM-DD"T"HH24:MI:SS.US"Z"') ELSE NULL END AS timestamp,
        p.json_value::text AS json,
        encode(sha256(convert_to(jsonb_build_array(to_jsonb(p)-'registration_timestamp'-'modification_timestamp'-'timestamp_array_value'-'tsvector_document',extract(epoch FROM p.registration_timestamp),extract(epoch FROM p.modification_timestamp),ARRAY(SELECT extract(epoch FROM t) FROM unnest(p.timestamp_array_value) t),p.xmin::text,pt.code,pt.is_managed_internally,dt.code,pt.is_multi_value,ref.perm_id,vt.code,v.code,v.is_managed_internally)::text,'UTF8')),'hex') AS revision
        FROM {table} p JOIN {assignments} a ON a.id=p.{assignment_id} JOIN property_types pt ON pt.id=a.prty_id JOIN data_types dt ON dt.id=pt.daty_id
        LEFT JOIN samples_all ref ON ref.id=p.samp_prop_id LEFT JOIN controlled_vocabulary_terms vt ON vt.id=p.cvte_id LEFT JOIN controlled_vocabularies v ON v.id=vt.covo_id
        WHERE p.{foreign}=$1 ORDER BY property_code,p.id LIMIT 4097"#
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(id)
        .fetch_all(connection)
        .await
        .map_err(|_| MappingError::Unavailable)?;
    if rows.len() as i64 != budget.get::<i64, _>("n") {
        return Err(MappingError::InvalidNativeRow);
    }
    let mut result = Properties::new();
    let mut hash = Sha256::new();
    for row in rows {
        if row.get::<i64, _>("owner_type") != expected_type {
            return Err(MappingError::InvalidNativeRow);
        }
        let revision: String = row.get("revision");
        hash.update(revision);
        let code: String = row.get("property_code");
        let datatype: String = row.get("datatype");
        let multi: bool = row.get("is_multi_value");
        let (multiplicity, values) = decode(&row, &datatype, multi)?;
        if let Some(previous) = result.get_mut(&code) {
            if previous.multiplicity != Multiplicity::UnorderedSet
                || previous.native_datatype != datatype
                || multiplicity != Multiplicity::UnorderedSet
            {
                return Err(MappingError::InvalidNativeRow);
            }
            previous.values.extend(values);
        } else {
            result.insert(
                code,
                PropertyValue {
                    native_datatype: datatype,
                    multiplicity,
                    values,
                },
            );
        }
    }
    for property in result.values_mut() {
        if property.multiplicity == Multiplicity::UnorderedSet {
            property.values.sort();
            if property.values.windows(2).any(|p| p[0] == p[1]) {
                return Err(MappingError::InvalidNativeRow);
            }
        }
    }
    Ok(Snapshot {
        values: result,
        revision: format!("{:x}", hash.finalize()),
    })
}

fn required(row: &PgRow, key: &str) -> Result<String, MappingError> {
    row.get::<Option<String>, _>(key)
        .ok_or(MappingError::InvalidNativeRow)
}
fn decode(
    row: &PgRow,
    datatype: &str,
    multi: bool,
) -> Result<(Multiplicity, Vec<ScalarValue>), MappingError> {
    if multi && !matches!(datatype, "SAMPLE" | "CONTROLLEDVOCABULARY") {
        return Err(MappingError::UnsupportedValue);
    }
    let array = match datatype {
        "ARRAY_INTEGER" => Some((
            "integers",
            ScalarValue::Integer as fn(String) -> ScalarValue,
        )),
        "ARRAY_REAL" => Some(("reals", ScalarValue::Real as fn(String) -> ScalarValue)),
        "ARRAY_STRING" => Some(("strings", ScalarValue::Text as fn(String) -> ScalarValue)),
        "ARRAY_TIMESTAMP" => Some((
            "timestamps",
            ScalarValue::Timestamp as fn(String) -> ScalarValue,
        )),
        _ => None,
    };
    if let Some((column, constructor)) = array {
        let values = row
            .get::<Option<Vec<Option<String>>>, _>(column)
            .ok_or(MappingError::InvalidNativeRow)?;
        let values = values
            .into_iter()
            .map(|value| value.map(constructor).unwrap_or(ScalarValue::Null))
            .collect();
        return Ok((Multiplicity::OrderedArray, values));
    }
    let value = match datatype {
        "VARCHAR" => ScalarValue::Text(required(row, "value")?),
        "MULTILINE_VARCHAR" => ScalarValue::MultilineText(required(row, "value")?),
        "INTEGER" => ScalarValue::Integer(required(row, "value")?),
        "REAL" => ScalarValue::Real(required(row, "value")?),
        "BOOLEAN" => ScalarValue::Boolean(match required(row, "value")?.as_str() {
            "true" => true,
            "false" => false,
            _ => return Err(MappingError::UnsupportedValue),
        }),
        "DATE" => ScalarValue::Date(required(row, "value")?),
        "TIMESTAMP" => ScalarValue::Timestamp(required(row, "timestamp")?),
        "HYPERLINK" => ScalarValue::Hyperlink(required(row, "value")?),
        "XML" => ScalarValue::Xml(required(row, "value")?),
        "JSON" => ScalarValue::Json(required(row, "json")?),
        "SAMPLE" => ScalarValue::Object(required(row, "reference")?),
        "CONTROLLEDVOCABULARY" => ScalarValue::Vocabulary {
            vocabulary_code: required(row, "vocabulary")?,
            term_code: required(row, "term")?,
        },
        _ => return Err(MappingError::UnsupportedValue),
    };
    Ok((
        if multi {
            Multiplicity::UnorderedSet
        } else {
            Multiplicity::Single
        },
        vec![value],
    ))
}
