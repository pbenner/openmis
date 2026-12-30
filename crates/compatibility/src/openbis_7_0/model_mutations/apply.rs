use super::{fields::*, *};

fn type_table(kind: DefinitionKind) -> Result<&'static str, MutationError> {
    match kind {
        DefinitionKind::Object => Ok("sample_types"),
        DefinitionKind::Collection => Ok("experiment_types"),
        DefinitionKind::Dataset => Ok("data_set_types"),
        _ => Err(MutationError::Invalid),
    }
}
async fn lookup(
    c: &mut PgConnection,
    table: &'static str,
    code: &str,
    internal: bool,
) -> Result<i64, MutationError> {
    let public = if internal {
        "CASE WHEN is_managed_internally THEN '$'||code ELSE code END"
    } else {
        "code"
    };
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT id FROM {table} WHERE ({public})=$1"
    )))
    .bind(code)
    .fetch_optional(c)
    .await
    .map_err(database_error)?
    .ok_or(MutationError::Changed)
}
async fn optional_id(
    c: &mut PgConnection,
    table: &'static str,
    code: Option<&str>,
    internal: bool,
) -> Result<Option<i64>, MutationError> {
    match code {
        None => Ok(None),
        Some(code) => lookup(c, table, code, internal).await.map(Some),
    }
}
async fn script(c: &mut PgConnection, value: Option<&str>) -> Result<Option<i64>, MutationError> {
    let Some(value) = value else { return Ok(None) };
    sqlx::query_scalar("SELECT id FROM scripts WHERE name=$1 AND script_type='ENTITY_VALIDATION'")
        .bind(value)
        .fetch_optional(c)
        .await
        .map_err(database_error)?
        .map(Some)
        .ok_or(MutationError::Unsupported)
}
fn one(count: u64) -> Result<(), MutationError> {
    if count == 1 {
        Ok(())
    } else {
        Err(MutationError::Changed)
    }
}
pub(super) async fn change(
    c: &mut PgConnection,
    change: &Change,
    id: i64,
    actor: i64,
    event: Option<i64>,
    reason: &str,
) -> Result<(), MutationError> {
    if change.kind == ChangeKind::Removal {
        return remove(c, &change.key, id, actor, event, reason).await;
    }
    let d = change.after.as_ref().ok_or(MutationError::Invalid)?;
    let create = change.kind == ChangeKind::Addition;
    // A global property change also changes derived assignment constraints.
    // Native property updates do not touch those assignment version timestamps.
    if !create && change.before.as_ref().is_some_and(|b| b.native == d.native) {
        return Ok(());
    }
    match d.key.kind {
        DefinitionKind::Object | DefinitionKind::Collection | DefinitionKind::Dataset => {
            entity_type(c, d, id, create).await
        }
        DefinitionKind::Property => {
            let metadata_changed = change
                .before
                .as_ref()
                .is_none_or(|b| b.native.get("metadata") != d.native.get("metadata"));
            property(c, d, id, actor, create, metadata_changed).await
        }
        DefinitionKind::Assignment => assignment(c, d, id, actor, create).await,
        DefinitionKind::Vocabulary => vocabulary(c, d, id, actor, create).await,
        DefinitionKind::Term => term(c, d, id, actor, create).await,
        DefinitionKind::Behavior => Err(MutationError::Unsupported),
    }
}
async fn entity_type(
    c: &mut PgConnection,
    d: &TargetDefinition,
    id: i64,
    create: bool,
) -> Result<(), MutationError> {
    let v = &d.native;
    let description = text(v, "description")?;
    let script = script(c, optional(v, "validation_behavior")?).await?;
    let code = &d.key.code;
    let result=match (d.key.kind,create) {
        (DefinitionKind::Object,true)=>sqlx::query("INSERT INTO sample_types(id,code,description,is_listable,generated_from_depth,part_of_depth,is_auto_generated_code,generated_code_prefix,is_subcode_unique,inherit_properties,show_parent_metadata,validation_script_id,is_managed_internally,modification_timestamp) VALUES($1,$2,$3,true,1,0,$4,$5,false,false,false,$6,false,clock_timestamp())")
            .bind(id).bind(code).bind(description).bind(flag(v,"auto_generate")?).bind(text(v,"prefix")?).bind(script).execute(c).await,
        (DefinitionKind::Object,false)=>sqlx::query("UPDATE sample_types SET description=$2,is_auto_generated_code=$3,generated_code_prefix=$4,validation_script_id=$5,modification_timestamp=clock_timestamp() WHERE id=$1")
            .bind(id).bind(description).bind(flag(v,"auto_generate")?).bind(text(v,"prefix")?).bind(script).execute(c).await,
        (DefinitionKind::Collection,true)=>sqlx::query("INSERT INTO experiment_types(id,code,description,validation_script_id,is_managed_internally,modification_timestamp) VALUES($1,$2,$3,$4,false,clock_timestamp())")
            .bind(id).bind(code).bind(description).bind(script).execute(c).await,
        (DefinitionKind::Collection,false)=>sqlx::query("UPDATE experiment_types SET description=$2,validation_script_id=$3,modification_timestamp=clock_timestamp() WHERE id=$1")
            .bind(id).bind(description).bind(script).execute(c).await,
        (DefinitionKind::Dataset,true)=>sqlx::query("INSERT INTO data_set_types(id,code,description,main_ds_path,main_ds_pattern,deletion_disallow,validation_script_id,is_managed_internally,modification_timestamp) VALUES($1,$2,$3,$4,$5,false,$6,false,clock_timestamp())")
            .bind(id).bind(code).bind(description).bind(optional(v,"main_path")?).bind(optional(v,"main_pattern")?).bind(script).execute(c).await,
        (DefinitionKind::Dataset,false)=>sqlx::query("UPDATE data_set_types SET description=$2,main_ds_path=$3,main_ds_pattern=$4,validation_script_id=$5,modification_timestamp=clock_timestamp() WHERE id=$1")
            .bind(id).bind(description).bind(optional(v,"main_path")?).bind(optional(v,"main_pattern")?).bind(script).execute(c).await,
        _=>return Err(MutationError::Invalid),
    }.map_err(database_error)?;
    one(result.rows_affected())
}
async fn property(
    c: &mut PgConnection,
    d: &TargetDefinition,
    id: i64,
    actor: i64,
    create: bool,
    metadata_changed: bool,
) -> Result<(), MutationError> {
    let v = &d.native;
    let datatype = lookup(c, "data_types", text(v, "data_type")?, false).await?;
    let vocabulary = optional_id(
        c,
        "controlled_vocabularies",
        optional(v, "vocabulary")?,
        true,
    )
    .await?;
    let reference = optional_id(c, "sample_types", optional(v, "reference_target")?, false).await?;
    let metadata = v
        .get("metadata")
        .filter(|v| v.is_object())
        .ok_or(MutationError::Invalid)?;
    let metadata = if create && metadata.as_object().is_some_and(|m| m.is_empty()) {
        None
    } else {
        Some(metadata)
    };
    let result=if create {
        sqlx::query("INSERT INTO property_types(id,code,label,description,daty_id,covo_id,saty_prop_id,is_multi_value,meta_data,is_managed_internally,pers_id_registerer,registration_timestamp) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,false,$10,clock_timestamp())")
            .bind(id).bind(&d.key.code).bind(text(v,"label")?).bind(text(v,"description")?).bind(datatype).bind(vocabulary).bind(reference).bind(flag(v,"multiple")?).bind(metadata).bind(actor).execute(c).await
    }else{
        sqlx::query("UPDATE property_types SET label=$2,description=$3,daty_id=$4,covo_id=$5,saty_prop_id=$6,is_multi_value=$7,meta_data=CASE WHEN $9 THEN $8 ELSE meta_data END,registration_timestamp=clock_timestamp() WHERE id=$1")
            .bind(id).bind(text(v,"label")?).bind(text(v,"description")?).bind(datatype).bind(vocabulary).bind(reference).bind(flag(v,"multiple")?).bind(metadata).bind(metadata_changed).execute(c).await
    }.map_err(database_error)?;
    one(result.rows_affected())
}
fn assignment_tables(
    kind: &str,
) -> Result<(&'static str, &'static str, &'static str), MutationError> {
    match kind {
        "object" => Ok(("sample_types", "sample_type_property_types", "saty_id")),
        "collection" => Ok((
            "experiment_types",
            "experiment_type_property_types",
            "exty_id",
        )),
        "dataset" => Ok(("data_set_types", "data_set_type_property_types", "dsty_id")),
        _ => Err(MutationError::Invalid),
    }
}
async fn assignment(
    c: &mut PgConnection,
    d: &TargetDefinition,
    id: i64,
    actor: i64,
    create: bool,
) -> Result<(), MutationError> {
    let v = &d.native;
    let (kind, code) = owner(&d.key)?;
    let (types, table, foreign) = assignment_tables(kind)?;
    if optional(v, "dynamic_behavior")?.is_some() || optional_flag(v, "internal")? == Some(true) {
        return Err(MutationError::Unsupported);
    }
    let result=if create {
        let parent=lookup(c,types,code,false).await?;let property=lookup(c,"property_types",&d.key.code,true).await?;
        let ordinal=match ordinal(v)? {Some(n)=>n,None=>sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT coalesce(max(ordinal),0)+1 FROM {table} WHERE {foreign}=$1"))).bind(parent).fetch_one(&mut *c).await.map_err(database_error)?};
        sqlx::query(sqlx::AssertSqlSafe(format!("INSERT INTO {table}(id,{foreign},prty_id,is_mandatory,ordinal,section,is_unique,is_shown_edit,show_raw_value,is_managed_internally,is_managed_internally_namespace,pers_id_registerer,registration_timestamp) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,false,false,$10,clock_timestamp())")))
            .bind(id).bind(parent).bind(property).bind(flag(v,"required")?).bind(ordinal).bind(text(v,"section")?).bind(optional_flag(v,"unique")?.unwrap_or(false)).bind(flag(v,"visible_in_edit")?).bind(flag(v,"show_raw_value")?).bind(actor).execute(c).await
    }else{
        // Native API assignment updates retain uniqueness/internal flags. The
        // inspection gate rejects proposals that would need to change them.
        sqlx::query(sqlx::AssertSqlSafe(format!("UPDATE {table} SET is_mandatory=$2,ordinal=coalesce($3,ordinal),section=$4,is_shown_edit=$5,show_raw_value=$6,registration_timestamp=clock_timestamp() WHERE id=$1")))
            .bind(id).bind(flag(v,"required")?).bind(ordinal(v)?).bind(text(v,"section")?).bind(flag(v,"visible_in_edit")?).bind(flag(v,"show_raw_value")?).execute(c).await
    }.map_err(database_error)?;
    one(result.rows_affected())
}
async fn vocabulary(
    c: &mut PgConnection,
    d: &TargetDefinition,
    id: i64,
    actor: i64,
    create: bool,
) -> Result<(), MutationError> {
    let v = &d.native;
    let result=if create {
        sqlx::query("INSERT INTO controlled_vocabularies(id,code,description,source_uri,is_chosen_from_list,is_managed_internally,pers_id_registerer,registration_timestamp,modification_timestamp) VALUES($1,$2,$3,$4,false,false,$5,clock_timestamp(),clock_timestamp())")
            .bind(id).bind(&d.key.code).bind(text(v,"description")?).bind(optional(v,"url_template")?).bind(actor).execute(c).await
    }else{
        sqlx::query("UPDATE controlled_vocabularies SET description=$2,source_uri=$3,modification_timestamp=clock_timestamp() WHERE id=$1")
            .bind(id).bind(text(v,"description")?).bind(optional(v,"url_template")?).execute(c).await
    }.map_err(database_error)?;
    one(result.rows_affected())
}
async fn term(
    c: &mut PgConnection,
    d: &TargetDefinition,
    id: i64,
    actor: i64,
    create: bool,
) -> Result<(), MutationError> {
    let v = &d.native;
    let result=if create {
        let parent=lookup(c,"controlled_vocabularies",d.key.owner.as_deref().ok_or(MutationError::Invalid)?,true).await?;
        sqlx::query("INSERT INTO controlled_vocabulary_terms(id,covo_id,code,label,description,ordinal,is_official,is_managed_internally,pers_id_registerer,registration_timestamp) VALUES($1,$2,$3,$4,$5,$6,$7,false,$8,clock_timestamp())")
            .bind(id).bind(parent).bind(&d.key.code).bind(text(v,"label")?).bind(text(v,"description")?).bind(ordinal(v)?.unwrap_or(1)).bind(flag(v,"official")?).bind(actor).execute(c).await
    }else{
        sqlx::query("UPDATE controlled_vocabulary_terms SET label=$2,description=$3,ordinal=coalesce($4,ordinal),is_official=$5,registration_timestamp=clock_timestamp() WHERE id=$1")
            .bind(id).bind(text(v,"label")?).bind(text(v,"description")?).bind(ordinal(v)?).bind(flag(v,"official")?).execute(c).await
    }.map_err(database_error)?;
    one(result.rows_affected())
}
async fn remove(
    c: &mut PgConnection,
    key: &DefinitionKey,
    id: i64,
    actor: i64,
    event: Option<i64>,
    reason: &str,
) -> Result<(), MutationError> {
    let table = match key.kind {
        DefinitionKind::Object | DefinitionKind::Collection | DefinitionKind::Dataset => {
            type_table(key.kind)?
        }
        DefinitionKind::Property => "property_types",
        DefinitionKind::Vocabulary => "controlled_vocabularies",
        DefinitionKind::Term => "controlled_vocabulary_terms",
        DefinitionKind::Assignment => assignment_tables(owner(key)?.0)?.1,
        DefinitionKind::Behavior => return Err(MutationError::Unsupported),
    };
    let count = sqlx::query(sqlx::AssertSqlSafe(format!(
        "DELETE FROM {table} WHERE id=$1"
    )))
    .bind(id)
    .execute(&mut *c)
    .await
    .map_err(database_error)?
    .rows_affected();
    one(count)?;
    if matches!(
        key.kind,
        DefinitionKind::Property | DefinitionKind::Vocabulary
    ) {
        let entity = if key.kind == DefinitionKind::Property {
            "PROPERTY_TYPE"
        } else {
            "VOCABULARY"
        };
        let event = event.ok_or(MutationError::Changed)?;
        sqlx::query("INSERT INTO events(id,event_type,description,reason,pers_id_registerer,registration_timestamp,entity_type,identifiers,content) VALUES($1,'DELETION',$2,$3,$4,clock_timestamp(),$5,$2,NULL)")
            .bind(event).bind(&key.code).bind(reason).bind(actor).bind(entity).execute(c).await.map_err(database_error)?;
    }
    Ok(())
}
