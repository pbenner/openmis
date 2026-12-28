//! Discover required behavior from native definitions, without running scripts.
use super::AssessmentError;
use sqlx::{PgConnection, Row};
use std::collections::BTreeSet;

/// Trusted inspection primitive. The caller supplies a read-only transaction or
/// a private test transaction; no native script source is executed or returned.
pub async fn inspect_in(c: &mut PgConnection) -> Result<BTreeSet<String>, AssessmentError> {
    let datatypes: Vec<String> =
        sqlx::query_scalar("SELECT code FROM data_types ORDER BY code LIMIT 257")
            .fetch_all(&mut *c)
            .await
            .map_err(|_| AssessmentError::Unavailable)?;
    if datatypes.len() > 256 || datatypes.iter().any(|c| c.len() > 128) {
        return Err(AssessmentError::Capacity);
    }
    let mut required: BTreeSet<_> = datatypes
        .into_iter()
        .map(|t| format!("datatype:{t}"))
        .collect();
    let scripts=sqlx::query("SELECT script_type,plugin_type,is_available,encode(sha256(convert_to(script,'UTF8')),'hex') AS digest FROM scripts WHERE id IN (SELECT validation_script_id FROM sample_types UNION SELECT validation_script_id FROM experiment_types UNION SELECT validation_script_id FROM data_set_types UNION SELECT script_id FROM sample_type_property_types UNION SELECT script_id FROM experiment_type_property_types UNION SELECT script_id FROM data_set_type_property_types) ORDER BY id LIMIT 4097").fetch_all(&mut *c).await.map_err(|_|AssessmentError::Unavailable)?;
    if scripts.len() > 4096 {
        return Err(AssessmentError::Capacity);
    }
    for row in scripts {
        let kind: Option<&str> = row.get("script_type");
        let plugin: Option<&str> = row.get("plugin_type");
        let digest: Option<&str> = row.get("digest");
        let available: Option<bool> = row.get("is_available");
        let name = format!(
            "script:{}:{}:{}:{}",
            kind.unwrap_or("unknown"),
            plugin.unwrap_or("unknown"),
            available.unwrap_or(false),
            digest.unwrap_or("missing")
        );
        if name.len() > 512 {
            return Err(AssessmentError::Capacity);
        }
        required.insert(name);
    }
    let prefixes:Vec<Option<String>>=sqlx::query_scalar("SELECT DISTINCT generated_code_prefix FROM sample_types WHERE is_auto_generated_code ORDER BY generated_code_prefix LIMIT 4097").fetch_all(&mut *c).await.map_err(|_|AssessmentError::Unavailable)?;
    if prefixes.len() > 4096 {
        return Err(AssessmentError::Capacity);
    }
    for prefix in prefixes {
        if prefix.as_ref().is_some_and(|p| {
            !p.is_empty()
                && p.len() <= 80
                && p.bytes()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
        }) {
            required.insert("native.codegen.continuous-prefix".into());
        } else {
            required.insert("native.codegen.unverified-prefix".into());
        }
    }
    for table in [
        "sample_type_property_types",
        "experiment_type_property_types",
        "data_set_type_property_types",
    ] {
        let rules:Vec<String>=sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT encode(sha256(convert_to(jsonb_build_array(pattern,pattern_type,pattern_regex)::text,'UTF8')),'hex') FROM {table} WHERE pattern IS NOT NULL OR pattern_type IS NOT NULL OR pattern_regex IS NOT NULL ORDER BY id LIMIT 4097"))).fetch_all(&mut *c).await.map_err(|_|AssessmentError::Unavailable)?;
        if rules.len() > 4096 {
            return Err(AssessmentError::Capacity);
        }
        required.extend(rules.into_iter().map(|r| format!("assignment-pattern:{r}")));
    }
    let properties:Vec<String>=sqlx::query_scalar("SELECT encode(sha256(convert_to(jsonb_build_array(schema,transformation)::text,'UTF8')),'hex') FROM property_types WHERE schema IS NOT NULL OR transformation IS NOT NULL ORDER BY id LIMIT 4097").fetch_all(&mut *c).await.map_err(|_|AssessmentError::Unavailable)?;
    if properties.len() > 4096 {
        return Err(AssessmentError::Capacity);
    }
    required.extend(
        properties
            .into_iter()
            .map(|r| format!("property-transform:{r}")),
    );
    let inherited: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM sample_types WHERE inherit_properties)")
            .fetch_one(&mut *c)
            .await
            .map_err(|_| AssessmentError::Unavailable)?;
    if inherited {
        required.insert("native.inherit-properties".into());
    }
    let multiplicities:Vec<(String,bool)>=sqlx::query_as("SELECT DISTINCT d.code,p.is_multi_value FROM property_types p JOIN data_types d ON d.id=p.daty_id ORDER BY d.code,p.is_multi_value LIMIT 257").fetch_all(&mut *c).await.map_err(|_|AssessmentError::Unavailable)?;
    if multiplicities.len() > 256 {
        return Err(AssessmentError::Capacity);
    }
    for (datatype, multi) in multiplicities {
        if multi && !matches!(datatype.as_str(), "SAMPLE" | "CONTROLLEDVOCABULARY") {
            required.insert(format!("multiplicity:unverified:{datatype}:multi"));
        }
    }
    if required.len() > 4096 {
        return Err(AssessmentError::Capacity);
    }
    Ok(required)
}
