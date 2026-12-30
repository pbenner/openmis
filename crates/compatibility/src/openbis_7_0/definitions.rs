//! Read-only reusable definitions for schema 213. Native content is not a source
//! maintainer approval, and reading a script never executes or approves it.
use super::{MappingError, NativeDefinition, properties::combine_revision};
use openmis_domain::metadata::definitions::*;
use sqlx::{PgConnection, Row, postgres::PgRow};
mod catalog;
mod lookup;
pub use lookup::{behavior_named_in, lookup_in};
mod reader;
mod rules;
pub use reader::{
    Definition, DefinitionCursor, DefinitionPage, DefinitionQuery, DefinitionReader, DefinitionView,
};

fn budget(after: i64, limit: u32) -> Result<(), MappingError> {
    if after < 0 || !(1..=256).contains(&limit) {
        Err(MappingError::InvalidBudget)
    } else {
        Ok(())
    }
}
fn tables(kind: EntityKind) -> (&'static str, &'static str, &'static str) {
    match kind {
        EntityKind::Object => ("sample_types", "sample_type_property_types", "saty_id"),
        EntityKind::Collection => (
            "experiment_types",
            "experiment_type_property_types",
            "exty_id",
        ),
        EntityKind::Dataset => ("data_set_types", "data_set_type_property_types", "dsty_id"),
    }
}
fn type_sql(kind: EntityKind) -> String {
    let (table, _, _) = tables(kind);
    format!(
        "SELECT t.*,t.meta_data::text AS metadata,encode(sha256(convert_to(jsonb_build_array(to_jsonb(t)-'modification_timestamp',extract(epoch FROM t.modification_timestamp),t.xmin::text)::text,'UTF8')),'hex') AS revision FROM {table} t"
    )
}
pub async fn entity_type_in(
    connection: &mut PgConnection,
    kind: EntityKind,
    code: &str,
) -> Result<Option<NativeDefinition<EntityType>>, MappingError> {
    let sql = sqlx::AssertSqlSafe(format!("{} WHERE t.code=$1", type_sql(kind)));
    let row = sqlx::query(sql)
        .bind(code)
        .fetch_optional(&mut *connection)
        .await
        .map_err(|_| MappingError::Unavailable)?;
    match row {
        Some(row) => Ok(Some(type_row(connection, kind, row).await?)),
        None => Ok(None),
    }
}
pub async fn types_after(
    connection: &mut PgConnection,
    kind: EntityKind,
    after: i64,
    limit: u32,
) -> Result<Vec<NativeDefinition<EntityType>>, MappingError> {
    budget(after, limit)?;
    let sql = sqlx::AssertSqlSafe(format!(
        "{} WHERE t.id>$1 ORDER BY t.id LIMIT $2",
        type_sql(kind)
    ));
    let rows = sqlx::query(sql)
        .bind(after)
        .bind(i64::from(limit))
        .fetch_all(&mut *connection)
        .await
        .map_err(|_| MappingError::Unavailable)?;
    let mut result = Vec::new();
    for row in rows {
        result.push(type_row(connection, kind, row).await?);
    }
    Ok(result)
}
async fn type_row(
    connection: &mut PgConnection,
    kind: EntityKind,
    row: PgRow,
) -> Result<NativeDefinition<EntityType>, MappingError> {
    let id: i64 = row.get("id");
    let internal: bool = row.get("is_managed_internally");
    let mut requirements = Vec::new();
    if internal {
        requirements.push(Requirement::InternalType);
    }
    if let Some(script) = row.get::<Option<i64>, _>("validation_script_id") {
        requirements.push(Requirement::ValidationScript(
            rules::behavior_in(connection, script).await?,
        ));
    }
    let object_options = if kind == EntityKind::Object {
        let options = ObjectTypeOptions {
            listable: row.get("is_listable"),
            generated_from_depth: row.get("generated_from_depth"),
            part_of_depth: row.get("part_of_depth"),
            auto_generated_code: row.get("is_auto_generated_code"),
            generated_code_prefix: row.get("generated_code_prefix"),
            subcode_unique: row.get("is_subcode_unique"),
            inherit_properties: row.get("inherit_properties"),
            show_parent_metadata: row.get("show_parent_metadata"),
        };
        if options.auto_generated_code {
            requirements.push(Requirement::GeneratedCode {
                prefix: options.generated_code_prefix.clone(),
            });
        }
        if options.inherit_properties {
            requirements.push(Requirement::InheritedValues);
        }
        Some(options)
    } else {
        None
    };
    let dataset_options = if kind == EntityKind::Dataset {
        Some(DatasetTypeOptions {
            main_path: row.get("main_ds_path"),
            main_pattern: row.get("main_ds_pattern"),
            deletion_disallow: row.get("deletion_disallow"),
        })
    } else {
        None
    };
    let assignments = rules::assignments(connection, kind, id).await?;
    let mut revision: String = row.get("revision");
    for assignment in &assignments {
        revision = combine_revision(&revision, &assignment.revision);
        let code = &assignment.definition.code;
        if assignment.unique {
            requirements.push(Requirement::UniqueProperty { code: code.clone() });
        }
        if assignment.definition.datatype == "SAMPLE" {
            requirements.push(Requirement::ObjectReference {
                code: code.clone(),
                target_type: assignment.definition.reference_type_code.clone(),
            });
        }
        if let Some(behavior) = &assignment.behavior {
            requirements.push(Requirement::AssignmentScript {
                code: code.clone(),
                behavior: behavior.clone(),
            });
        }
        if let Some(schema) = &assignment.definition.schema {
            requirements.push(Requirement::PropertySchema {
                code: code.clone(),
                schema: schema.clone(),
            });
        }
        if let Some(source) = &assignment.definition.transformation {
            requirements.push(Requirement::Transformation {
                code: code.clone(),
                source: source.clone(),
            });
        }
        if assignment.pattern.is_some()
            || assignment.pattern_kind.is_some()
            || assignment.pattern_regex.is_some()
        {
            requirements.push(Requirement::Pattern {
                code: code.clone(),
                pattern: assignment.pattern.clone(),
                kind: assignment.pattern_kind.clone(),
                regex: assignment.pattern_regex.clone(),
            });
        }
    }
    for requirement in &requirements {
        if let Requirement::ValidationScript(behavior) = requirement {
            revision = combine_revision(&revision, &behavior.revision);
        }
    }
    let mut groups = Vec::new();
    let mut annotations = Vec::new();
    if kind == EntityKind::Object {
        let rows=sqlx::query("SELECT g.code,g.is_managed_internally,g.meta_data::text AS metadata,encode(sha256(convert_to(jsonb_build_array(g.code,g.is_managed_internally,g.meta_data)::text,'UTF8')),'hex') AS revision FROM sample_type_type_groups a JOIN type_groups g ON g.id=a.tg_id WHERE a.saty_id=$1 ORDER BY g.id LIMIT 4097").bind(id).fetch_all(&mut *connection).await.map_err(|_|MappingError::Unavailable)?;
        if rows.len() > 4096 {
            return Err(MappingError::InvalidBudget);
        }
        for row in rows {
            revision = combine_revision(&revision, row.get("revision"));
            groups.push(TypeGroup {
                code: row.get("code"),
                internal: row.get("is_managed_internally"),
                metadata: row.get("metadata"),
            });
        }
        (annotations, revision) = rules::annotations(connection, "saty_id", id, revision).await?;
    }
    Ok(NativeDefinition {
        technical_id: id,
        entity: EntityType {
            kind,
            code: row.get("code"),
            description: row.get("description"),
            internal,
            metadata: row.get("metadata"),
            revision,
            ancestry: Vec::new(),
            groups,
            object_options,
            dataset_options,
            assignments,
            requirements,
            annotations,
        },
    })
}

pub async fn properties_after(
    connection: &mut PgConnection,
    after: i64,
    limit: u32,
) -> Result<Vec<NativeDefinition<PropertyDefinition>>, MappingError> {
    budget(after, limit)?;
    let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
        "SELECT {} {} WHERE pt.id>$1 ORDER BY pt.id LIMIT $2",
        rules::PROPERTY_COLUMNS,
        rules::PROPERTY_FROM
    )))
    .bind(after)
    .bind(i64::from(limit))
    .fetch_all(&mut *connection)
    .await
    .map_err(|_| MappingError::Unavailable)?;
    let mut result = Vec::new();
    for row in rows {
        result.push(rules::property_row(connection, &row).await?);
    }
    Ok(result)
}
pub async fn vocabularies_after(
    connection: &mut PgConnection,
    after: i64,
    limit: u32,
) -> Result<Vec<NativeDefinition<Vocabulary>>, MappingError> {
    budget(after, limit)?;
    let rows=sqlx::query("SELECT v.*,CASE WHEN v.is_managed_internally THEN '$'||v.code ELSE v.code END AS public_code,encode(sha256(convert_to(jsonb_build_array(to_jsonb(v)-'registration_timestamp'-'modification_timestamp',extract(epoch FROM v.registration_timestamp),extract(epoch FROM v.modification_timestamp),v.xmin::text)::text,'UTF8')),'hex') AS revision FROM controlled_vocabularies v WHERE v.id>$1 ORDER BY v.id LIMIT $2")
        .bind(after).bind(i64::from(limit)).fetch_all(connection).await.map_err(|_|MappingError::Unavailable)?;
    Ok(rows
        .into_iter()
        .map(|row| NativeDefinition {
            technical_id: row.get("id"),
            entity: Vocabulary {
                code: row.get("public_code"),
                description: row.get("description"),
                internal: row.get("is_managed_internally"),
                chosen_from_list: row.get("is_chosen_from_list"),
                source_uri: row.get("source_uri"),
                revision: row.get("revision"),
            },
        })
        .collect())
}
pub async fn terms_after(
    connection: &mut PgConnection,
    vocabulary: &str,
    after: i64,
    limit: u32,
) -> Result<Vec<NativeDefinition<VocabularyTerm>>, MappingError> {
    budget(after, limit)?;
    let rows=sqlx::query("SELECT t.*,encode(sha256(convert_to(jsonb_build_array(to_jsonb(t)-'registration_timestamp',extract(epoch FROM t.registration_timestamp),t.xmin::text,v.code,v.is_managed_internally)::text,'UTF8')),'hex') AS revision FROM controlled_vocabulary_terms t JOIN controlled_vocabularies v ON v.id=t.covo_id WHERE (CASE WHEN v.is_managed_internally THEN '$'||v.code ELSE v.code END)=$1 AND t.id>$2 ORDER BY t.id LIMIT $3")
        .bind(vocabulary).bind(after).bind(i64::from(limit)).fetch_all(connection).await.map_err(|_|MappingError::Unavailable)?;
    Ok(rows
        .into_iter()
        .map(|row| NativeDefinition {
            technical_id: row.get("id"),
            entity: VocabularyTerm {
                code: row.get("code"),
                vocabulary_code: vocabulary.into(),
                label: row.get("label"),
                description: row.get("description"),
                ordinal: row.get("ordinal"),
                official: row.get("is_official"),
                internal: row.get("is_managed_internally"),
                revision: row.get("revision"),
            },
        })
        .collect())
}
