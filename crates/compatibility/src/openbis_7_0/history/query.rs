use super::*;
use sqlx::Row;

struct Source {
    table: &'static str,
    owner: &'static str,
    assignment: Option<(&'static str, &'static str)>,
    current: bool,
}
fn sources(kind: RecordKind) -> Vec<Source> {
    let (property, history, foreign, assignment, assignments, relation, owner) = match kind {
        RecordKind::Spaces => return vec![],
        RecordKind::Projects => {
            return vec![Source {
                table: "project_relationships_history",
                owner: "main_proj_id",
                assignment: None,
                current: false,
            }];
        }
        RecordKind::Collections => (
            "experiment_properties",
            "experiment_properties_history",
            "expe_id",
            "etpt_id",
            "experiment_type_property_types",
            "experiment_relationships_history",
            "main_expe_id",
        ),
        RecordKind::Objects => (
            "sample_properties",
            "sample_properties_history",
            "samp_id",
            "stpt_id",
            "sample_type_property_types",
            "sample_relationships_history",
            "main_samp_id",
        ),
        RecordKind::Datasets => (
            "data_set_properties",
            "data_set_properties_history",
            "ds_id",
            "dstpt_id",
            "data_set_type_property_types",
            "data_set_relationships_history",
            "main_data_id",
        ),
    };
    let mut result = vec![
        Source {
            table: history,
            owner: foreign,
            assignment: Some((assignments, assignment)),
            current: false,
        },
        Source {
            table: property,
            owner: foreign,
            assignment: Some((assignments, assignment)),
            current: true,
        },
        Source {
            table: relation,
            owner,
            assignment: None,
            current: false,
        },
    ];
    if kind == RecordKind::Datasets {
        result.push(Source {
            table: "data_set_copies_history",
            owner: "data_id",
            assignment: None,
            current: false,
        });
    }
    result
}
fn select(source: &Source) -> String {
    let (start, end) = if source.current {
        ("p.modification_timestamp", "NULL::timestamptz")
    } else {
        ("p.valid_from_timestamp", "p.valid_until_timestamp")
    };
    let mut fields = format!(
        "'from',(extract(epoch FROM {start})*1000000)::bigint,'until',(extract(epoch FROM {end})*1000000)::bigint"
    );
    let mut joins = String::new();
    if let Some((assignments, assignment)) = source.assignment {
        joins = format!(
            "LEFT JOIN {assignments} a ON a.id=p.{assignment} LEFT JOIN property_types pt ON pt.id=a.prty_id LEFT JOIN data_types dt ON dt.id=pt.daty_id"
        );
        fields.push_str(", 'code',CASE WHEN pt.is_managed_internally THEN '$'||pt.code ELSE pt.code END,'datatype',dt.code,'json',p.json_value::text,'integers',p.integer_array_value::text[],'reals',p.real_array_value::text[],'strings',p.string_array_value::text[],'timestamps',CASE WHEN p.timestamp_array_value IS NULL THEN NULL ELSE ARRAY(SELECT to_char(t AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') FROM unnest(p.timestamp_array_value) t) END");
        if source.current {
            joins.push_str(" LEFT JOIN controlled_vocabulary_terms v ON v.id=p.cvte_id LEFT JOIN controlled_vocabularies c ON c.id=v.covo_id LEFT JOIN samples_all s ON s.id=p.samp_prop_id");
            fields.push_str(", 'vocabulary_term',v.code||' ['||c.code||']','sample',coalesce(s.perm_id,p.samp_prop_id::text)");
        }
    }
    format!(
        "SELECT (to_jsonb(p)-'registration_timestamp'-'modification_timestamp'-'valid_from_timestamp'-'valid_until_timestamp'-'timestamp_array_value'-'json_value'-'tsvector_document') || jsonb_build_object({fields}) AS value FROM {} p {joins} WHERE p.{}=$1 ORDER BY p.id LIMIT $2",
        source.table, source.owner
    )
}
pub(super) async fn rows(
    c: &mut PgConnection,
    kind: RecordKind,
    owner: i64,
    settings: ReadSettings,
) -> Result<Vec<HistoryEntry>, ReadError> {
    let mut result = Vec::new();
    let mut bytes = 0_i64;
    for source in sources(kind) {
        let sql = select(&source);
        let size=sqlx::query(sqlx::AssertSqlSafe(format!("SELECT count(*)::bigint AS n,coalesce(sum(octet_length(value::text)),0)::bigint AS bytes FROM ({sql}) bounded")))
            .bind(owner).bind(i64::from(settings.max_scan)+1).fetch_one(&mut *c).await.map_err(|_|ReadError::Unavailable)?;
        let n: i64 = size.get("n");
        bytes += size.get::<i64, _>("bytes");
        if n + result.len() as i64 > i64::from(settings.max_scan)
            || bytes > settings.max_native_bytes as i64
        {
            return Err(ReadError::Capacity);
        }
        let rows: Vec<serde_json::Value> = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
            .bind(owner)
            .bind(i64::from(settings.max_scan) + 1)
            .fetch_all(&mut *c)
            .await
            .map_err(|_| ReadError::Unavailable)?;
        if rows.len() as i64 != n {
            return Err(ReadError::Unavailable);
        }
        for row in rows {
            result.push(decode(kind, &source, row)?);
        }
    }
    result.sort_by_key(key);
    Ok(result)
}
fn text(v: &serde_json::Value, name: &str) -> Option<String> {
    v.get(name).and_then(|v| v.as_str()).map(str::to_owned)
}
fn required(v: &serde_json::Value, name: &str) -> Result<String, ReadError> {
    text(v, name).ok_or(ReadError::Unavailable)
}
fn decode(
    kind: RecordKind,
    source: &Source,
    v: serde_json::Value,
) -> Result<HistoryEntry, ReadError> {
    let id = v["id"]
        .as_i64()
        .filter(|x| *x > 0)
        .ok_or(ReadError::Unavailable)?;
    let change = if source.assignment.is_some() {
        let mut values = Vec::new();
        for (field, constructor) in [
            ("value", HistoryValue::Text as fn(String) -> HistoryValue),
            ("vocabulary_term", HistoryValue::VocabularyLabel),
            ("sample", HistoryValue::Object),
            ("json", HistoryValue::Json),
        ] {
            if let Some(value) = text(&v, field) {
                values.push(constructor(value));
            }
        }
        for field in ["integers", "reals", "strings", "timestamps"] {
            if let Some(array) = v[field].as_array() {
                let a = array
                    .iter()
                    .map(|value| {
                        if value.is_null() {
                            Ok(None)
                        } else {
                            value
                                .as_str()
                                .map(|s| Some(s.to_owned()))
                                .ok_or(ReadError::Unavailable)
                        }
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                values.push(HistoryValue::Array(a));
            }
        }
        if values.len() > 1 {
            return Err(ReadError::Unavailable);
        }
        HistoryChange::Property {
            code: required(&v, "code")?,
            datatype: required(&v, "datatype")?,
            value: values.pop().unwrap_or(HistoryValue::Absent),
        }
    } else if source.table == "data_set_copies_history" {
        HistoryChange::ContentCopy {
            content_copy_id: v["cc_id"].as_i64().map(|x| x.to_string()),
            external_code: text(&v, "external_code"),
            path: text(&v, "path"),
            git_commit_hash: text(&v, "git_commit_hash"),
            git_repository_id: text(&v, "git_repository_id"),
            external_management_id: v["edms_id"].as_i64().map(|x| x.to_string()),
            external_management_code: text(&v, "edms_code"),
            external_management_label: text(&v, "edms_label"),
            external_management_address: text(&v, "edms_address"),
        }
    } else {
        HistoryChange::Relationship {
            relation: text(&v, "relation_type"),
            ordinal: v["ordinal"]
                .as_i64()
                .map(i32::try_from)
                .transpose()
                .map_err(|_| ReadError::Unavailable)?,
            native_kind: text(&v, "entity_kind"),
            related_id: text(&v, "entity_perm_id"),
            annotations_json: v
                .get("annotations")
                .filter(|v| !v.is_null())
                .map(|v| v.to_string()),
            redacted: false,
        }
    };
    Ok(HistoryEntry {
        id: format!("history1:{}:{id}", source.table),
        entity_kind: kind.name().into(),
        entity_id: String::new(),
        actor_id: v["pers_id_author"].as_i64().map(|x| x.to_string()),
        valid_from_unix_micros: v["from"].as_i64().ok_or(ReadError::Unavailable)?,
        valid_until_unix_micros: v["until"].as_i64(),
        change,
        provenance: NativeHistoryOrigin {
            table: source.table.into(),
            technical_id: id,
            current_property: source.current,
        },
    })
}
pub(super) fn key(entry: &HistoryEntry) -> (i64, String, i64) {
    (
        entry.valid_from_unix_micros,
        entry.provenance.table.clone(),
        entry.provenance.technical_id,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn historical_and_current_arrays_keep_null_positions_and_empty_strings() {
        let kind = RecordKind::Objects;
        let sources = sources(kind);
        for current in [false, true] {
            let source = sources
                .iter()
                .find(|s| s.assignment.is_some() && s.current == current)
                .unwrap();
            for (field, datatype, member) in [
                ("strings", "ARRAY_STRING", ""),
                ("integers", "ARRAY_INTEGER", "0"),
                ("reals", "ARRAY_REAL", "-1.5"),
                (
                    "timestamps",
                    "ARRAY_TIMESTAMP",
                    "2026-07-02T00:00:00.000000Z",
                ),
            ] {
                let row = json!({
                    "id": 1, "from": 2, "code": "VALUES", "datatype": datatype,
                    (field): [member, null]
                });
                let entry = decode(kind, source, row).unwrap();
                assert_eq!(
                    entry.change,
                    HistoryChange::Property {
                        code: "VALUES".into(),
                        datatype: datatype.into(),
                        value: HistoryValue::Array(vec![Some(member.into()), None]),
                    }
                );
            }
        }
    }
}
