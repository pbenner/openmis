use super::*;
use sha2::{Digest, Sha256};

pub(super) const PROPERTY_COLUMNS: &str = "pt.id AS property_id,CASE WHEN pt.is_managed_internally THEN '$'||pt.code ELSE pt.code END AS public_code,pt.label,pt.description,dt.code AS datatype,pt.is_multi_value,pt.is_managed_internally AS property_internal,CASE WHEN v.is_managed_internally THEN '$'||v.code ELSE v.code END AS vocabulary,st.code AS reference,pt.meta_data::text AS metadata,pt.schema,pt.transformation,encode(sha256(convert_to(jsonb_build_array(to_jsonb(pt)-'registration_timestamp',extract(epoch FROM pt.registration_timestamp),pt.xmin::text,dt.code,v.code,v.is_managed_internally,st.code)::text,'UTF8')),'hex') AS property_revision";
pub(super) const PROPERTY_FROM: &str = "FROM property_types pt JOIN data_types dt ON dt.id=pt.daty_id LEFT JOIN controlled_vocabularies v ON v.id=pt.covo_id LEFT JOIN sample_types st ON st.id=pt.saty_prop_id";

pub(super) async fn property_row(
    connection: &mut PgConnection,
    row: &PgRow,
) -> Result<NativeDefinition<PropertyDefinition>, MappingError> {
    let id: i64 = row.get("property_id");
    let (annotations, revision) =
        annotations(connection, "prty_id", id, row.get("property_revision")).await?;
    Ok(NativeDefinition {
        technical_id: id,
        entity: PropertyDefinition {
            code: row.get("public_code"),
            label: row.get("label"),
            description: row.get("description"),
            datatype: row.get("datatype"),
            multivalued: row.get("is_multi_value"),
            internal: row.get("property_internal"),
            vocabulary_code: row.get("vocabulary"),
            reference_type_code: row.get("reference"),
            unit: None,
            metadata: row.get("metadata"),
            schema: row.get("schema"),
            transformation: row.get("transformation"),
            revision,
            annotations,
        },
    })
}
pub(super) async fn assignments(
    connection: &mut PgConnection,
    kind: EntityKind,
    id: i64,
) -> Result<Vec<PropertyAssignment>, MappingError> {
    let (_, table, foreign) = tables(kind);
    // Only sample assignments have the native is_displayed column.
    let visible = if kind == EntityKind::Object {
        "a.is_displayed"
    } else {
        "true"
    };
    let sql = format!(
        "SELECT {PROPERTY_COLUMNS},a.id AS assignment_id,a.is_mandatory,a.is_managed_internally AS assignment_internal,a.is_managed_internally_namespace,{visible} AS visible,a.is_shown_edit,a.show_raw_value,a.is_unique,a.ordinal,a.section,a.pattern,a.pattern_type,a.pattern_regex,a.script_id,encode(sha256(convert_to(jsonb_build_array(to_jsonb(a)-'registration_timestamp',extract(epoch FROM a.registration_timestamp),a.xmin::text)::text,'UTF8')),'hex') AS assignment_revision {PROPERTY_FROM} JOIN {table} a ON a.prty_id=pt.id WHERE a.{foreign}=$1 ORDER BY a.ordinal,a.id LIMIT 4097"
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(id)
        .fetch_all(&mut *connection)
        .await
        .map_err(|_| MappingError::Unavailable)?;
    if rows.len() > 4096 {
        return Err(MappingError::InvalidBudget);
    }
    let mut result = Vec::new();
    for row in rows {
        let id: i64 = row.get("assignment_id");
        let definition = property_row(connection, &row).await?.entity;
        let behavior = match row.get::<Option<i64>, _>("script_id") {
            Some(id) => Some(behavior_in(connection, id).await?),
            None => None,
        };
        let mut revision = combine_revision(row.get("assignment_revision"), &definition.revision);
        if let Some(behavior) = &behavior {
            revision = combine_revision(&revision, &behavior.revision);
        }
        let annotation = if kind == EntityKind::Object {
            let (annotations, new_revision) =
                annotations(connection, "stpt_id", id, revision).await?;
            revision = new_revision;
            annotations
        } else {
            Vec::new()
        };
        result.push(PropertyAssignment {
            id,
            definition,
            required: row.get("is_mandatory"),
            internal: row.get("assignment_internal"),
            internal_namespace: row.get("is_managed_internally_namespace"),
            visible: row.get("visible"),
            editable: row.get("is_shown_edit"),
            show_raw_value: row.get("show_raw_value"),
            unique: row.get("is_unique"),
            ordinal: row.get("ordinal"),
            section: row.get("section"),
            pattern: row.get("pattern"),
            pattern_kind: row.get("pattern_type"),
            pattern_regex: row.get("pattern_regex"),
            behavior,
            annotations: annotation,
            revision,
        });
    }
    Ok(result)
}
pub(super) async fn behavior_in(
    connection: &mut PgConnection,
    id: i64,
) -> Result<BehaviorReference, MappingError> {
    // Native source is retained for identity/evidence only. No interpreter or
    // subprocess exists on this path. A separate verified capability is required.
    let row=sqlx::query("SELECT id,name,script_type,entity_kind,plugin_type,description,CASE WHEN octet_length(script)<=1048576 THEN script ELSE NULL END AS source,is_available,encode(sha256(convert_to(jsonb_build_array(to_jsonb(s)-'registration_timestamp',extract(epoch FROM registration_timestamp),xmin::text)::text,'UTF8')),'hex') AS revision FROM scripts s WHERE id=$1")
        .bind(id).fetch_optional(connection).await.map_err(|_|MappingError::Unavailable)?.ok_or(MappingError::InvalidNativeRow)?;
    let source = row
        .get::<Option<String>, _>("source")
        .ok_or(MappingError::InvalidBudget)?;
    Ok(BehaviorReference {
        id: row.get("name"),
        technical_id: row.get("id"),
        kind: row.get("script_type"),
        entity_kind: row.get("entity_kind"),
        plugin_type: row.get("plugin_type"),
        description: row.get("description"),
        source_sha256: format!("{:x}", Sha256::digest(source.as_bytes())),
        source,
        available: row.get("is_available"),
        revision: row.get("revision"),
    })
}
pub(super) async fn annotations(
    connection: &mut PgConnection,
    foreign: &'static str,
    id: i64,
    mut revision: String,
) -> Result<(Vec<SemanticAnnotation>, String), MappingError> {
    if !matches!(foreign, "saty_id" | "prty_id" | "stpt_id") {
        return Err(MappingError::InvalidNativeRow);
    }
    let rows=sqlx::query(sqlx::AssertSqlSafe(format!("SELECT a.*,encode(sha256(convert_to(jsonb_build_array(to_jsonb(a)-'creation_date',extract(epoch FROM a.creation_date),a.xmin::text)::text,'UTF8')),'hex') AS revision FROM semantic_annotations a WHERE a.{foreign}=$1 ORDER BY a.id LIMIT 4097")))
        .bind(id).fetch_all(connection).await.map_err(|_|MappingError::Unavailable)?;
    if rows.len() > 4096 {
        return Err(MappingError::InvalidBudget);
    }
    let mut result = Vec::new();
    for row in rows {
        revision = combine_revision(&revision, row.get("revision"));
        result.push(SemanticAnnotation {
            id: row.get("perm_id"),
            predicate_ontology: row.get("predicate_ontology_id"),
            predicate_version: row.get("predicate_ontology_version"),
            predicate_accession: row.get("predicate_accession_id"),
            descriptor_ontology: row.get("descriptor_ontology_id"),
            descriptor_version: row.get("descriptor_ontology_version"),
            descriptor_accession: row.get("descriptor_accession_id"),
        });
    }
    Ok((result, revision))
}
