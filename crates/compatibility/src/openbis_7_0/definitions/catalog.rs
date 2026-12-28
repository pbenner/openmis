//! Bounded selection and byte preflight before materializing nested definitions.
//! SQL fragments below are release-owned identifiers, never request strings.
use super::{
    reader::{Definition, DefinitionQuery},
    *,
};
use crate::openbis_7_0::records::{ReadError, RecordKind};
pub(super) struct Head {
    pub id: i64,
    pub code: String,
    pub internal: bool,
}
fn failure(error: MappingError) -> ReadError {
    match error {
        MappingError::InvalidBudget => ReadError::Capacity,
        _ => ReadError::Unavailable,
    }
}
fn entity_kind(kind: RecordKind) -> Result<EntityKind, ReadError> {
    match kind {
        RecordKind::Collections => Ok(EntityKind::Collection),
        RecordKind::Objects => Ok(EntityKind::Object),
        RecordKind::Datasets => Ok(EntityKind::Dataset),
        _ => Err(ReadError::Invalid),
    }
}
fn shape(query: &DefinitionQuery) -> Result<(&'static str, &'static str, &'static str), ReadError> {
    Ok(match query {
        DefinitionQuery::Types(kind) => (
            match entity_kind(*kind)? {
                EntityKind::Collection => "experiment_types t",
                EntityKind::Object => "sample_types t",
                EntityKind::Dataset => "data_set_types t",
            },
            "t.code",
            "t.is_managed_internally",
        ),
        DefinitionQuery::Properties => (
            "property_types t",
            "CASE WHEN t.is_managed_internally THEN '$'||t.code ELSE t.code END",
            "t.is_managed_internally",
        ),
        DefinitionQuery::Vocabularies => (
            "controlled_vocabularies t",
            "CASE WHEN t.is_managed_internally THEN '$'||t.code ELSE t.code END",
            "t.is_managed_internally",
        ),
        DefinitionQuery::Terms(_) => (
            "controlled_vocabulary_terms t JOIN controlled_vocabularies v ON v.id=t.covo_id",
            "t.code",
            "t.is_managed_internally OR v.is_managed_internally",
        ),
    })
}
pub(super) async fn heads(
    c: &mut PgConnection,
    query: &DefinitionQuery,
    after: i64,
    limit: u32,
    code: Option<&str>,
) -> Result<Vec<Head>, ReadError> {
    if after < 0 || limit == 0 || limit > 256 {
        return Err(ReadError::Invalid);
    }
    let (from, public, internal) = shape(query)?;
    let predicate = if code.is_some() {
        format!("({public})=$3")
    } else {
        "$3::text IS NULL".into()
    };
    let vocabulary = if matches!(query, DefinitionQuery::Terms(_)) {
        "(CASE WHEN v.is_managed_internally THEN '$'||v.code ELSE v.code END)=$4"
    } else {
        "$4::text IS NULL"
    };
    let sql = format!(
        "SELECT t.id,({public}) AS code,({internal}) AS internal FROM {from} WHERE t.id>$1 AND {predicate} AND {vocabulary} ORDER BY t.id LIMIT $2"
    );
    let parent = match query {
        DefinitionQuery::Terms(code) => Some(code.as_str()),
        _ => None,
    };
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(after)
        .bind(i64::from(limit))
        .bind(code)
        .bind(parent)
        .fetch_all(c)
        .await
        .map_err(|_| ReadError::Unavailable)?;
    Ok(rows
        .into_iter()
        .map(|r| Head {
            id: r.get("id"),
            code: r.get("code"),
            internal: r.get("internal"),
        })
        .collect())
}
pub(super) async fn load(
    c: &mut PgConnection,
    query: &DefinitionQuery,
    head: &Head,
) -> Result<Definition, ReadError> {
    let result = match query {
        DefinitionQuery::Types(kind) => entity_type_in(c, entity_kind(*kind)?, &head.code)
            .await
            .map_err(failure)?
            .map(|r| Definition::Type(Box::new(r))),
        DefinitionQuery::Properties => properties_after(c, head.id - 1, 1)
            .await
            .map_err(failure)?
            .pop()
            .map(|r| Definition::Property(Box::new(r))),
        DefinitionQuery::Vocabularies => vocabularies_after(c, head.id - 1, 1)
            .await
            .map_err(failure)?
            .pop()
            .map(Definition::Vocabulary),
        DefinitionQuery::Terms(code) => terms_after(c, code, head.id - 1, 1)
            .await
            .map_err(failure)?
            .pop()
            .map(Definition::Term),
    };
    let result = result.ok_or(ReadError::Unavailable)?;
    let id = match &result {
        Definition::Type(r) => r.technical_id,
        Definition::Property(r) => r.technical_id,
        Definition::Vocabulary(r) => r.technical_id,
        Definition::Term(r) => r.technical_id,
    };
    if id != head.id {
        return Err(ReadError::Unavailable);
    }
    Ok(result)
}
pub(super) async fn size(
    c: &mut PgConnection,
    query: &DefinitionQuery,
    id: i64,
    limit: usize,
) -> Result<usize, ReadError> {
    let (from, _, _) = shape(query)?;
    let mut extra = String::new();
    match query {
        DefinitionQuery::Types(kind)=>{
            let (_,assignments,foreign)=tables(entity_kind(*kind)?);
            extra=format!("+coalesce((SELECT sum(octet_length(to_jsonb(a)::text)::bigint+octet_length(to_jsonb(p)::text)::bigint+coalesce(octet_length(to_jsonb(s)::text),0)::bigint+octet_length(d.code)+coalesce(octet_length(v.code),0)+coalesce(octet_length(r.code),0)) FROM {assignments} a JOIN property_types p ON p.id=a.prty_id JOIN data_types d ON d.id=p.daty_id LEFT JOIN controlled_vocabularies v ON v.id=p.covo_id LEFT JOIN sample_types r ON r.id=p.saty_prop_id LEFT JOIN scripts s ON s.id=a.script_id WHERE a.{foreign}=t.id),0)
                +coalesce((SELECT octet_length(to_jsonb(s)::text)::bigint FROM scripts s WHERE s.id=t.validation_script_id),0)
                +coalesce((SELECT sum(octet_length(to_jsonb(n)::text)::bigint) FROM semantic_annotations n WHERE n.prty_id IN (SELECT a.prty_id FROM {assignments} a WHERE a.{foreign}=t.id)),0)");
            if *kind==RecordKind::Objects {
                extra.push_str("+coalesce((SELECT sum(octet_length(to_jsonb(n)::text)::bigint) FROM semantic_annotations n WHERE n.saty_id=t.id OR n.stpt_id IN (SELECT a.id FROM sample_type_property_types a WHERE a.saty_id=t.id)),0)
                    +coalesce((SELECT sum(octet_length(to_jsonb(g)::text)::bigint) FROM sample_type_type_groups a JOIN type_groups g ON g.id=a.tg_id WHERE a.saty_id=t.id),0)");
            }
        },
        DefinitionQuery::Properties=>extra="+coalesce((SELECT sum(octet_length(to_jsonb(n)::text)::bigint) FROM semantic_annotations n WHERE n.prty_id=t.id),0)+coalesce((SELECT octet_length(d.code)+coalesce(octet_length(v.code),0)+coalesce(octet_length(r.code),0) FROM data_types d LEFT JOIN controlled_vocabularies v ON v.id=t.covo_id LEFT JOIN sample_types r ON r.id=t.saty_prop_id WHERE d.id=t.daty_id),0)".into(),
        _=>{},
    }
    let sql = format!(
        "SELECT (octet_length(to_jsonb(t)::text)::bigint {extra})::bigint FROM {from} WHERE t.id=$1"
    );
    let bytes: Option<i64> = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
        .bind(id)
        .fetch_optional(c)
        .await
        .map_err(|_| ReadError::Unavailable)?;
    let bytes = usize::try_from(bytes.ok_or(ReadError::Unavailable)?)
        .map_err(|_| ReadError::Unavailable)?;
    if bytes > limit {
        return Err(ReadError::Capacity);
    }
    Ok(bytes)
}
