//! Bounded control-store projections. Application services enforce current
//! native authorization and recheck this publication revision before disclosure.
use crate::{control::ControlStore, management::ManagementError};
use openmis_domain::catalog::CatalogRelease;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ModelReadQuery {
    Catalog,
    Models,
    Applications { model_id: Option<String> },
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelReadRow {
    pub key: String,
    pub release: CatalogRelease,
    pub required_capabilities: Vec<String>,
    pub active: bool,
    pub application: Option<Value>,
}
fn failure(_: sqlx::Error) -> ManagementError {
    ManagementError::Unavailable
}
fn id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 512 && !s.contains('\0')
}

impl ControlStore {
    /// Also available while Java owns native writes: these are immutable catalog
    /// and published application facts, not a claim about current native state.
    pub async fn model_read_revision(&self) -> Result<String, ManagementError> {
        self.management_read_revision(&["native:access", "models:catalog", "models:applications"])
            .await
    }
    pub async fn model_read_rows(
        &self,
        query: &ModelReadQuery,
        after: Option<&str>,
        exact: Option<&str>,
        limit: u16,
        include_fixtures: bool,
        max_bytes: usize,
    ) -> Result<Vec<ModelReadRow>, ManagementError> {
        if !(1..=201).contains(&limit)
            || !(1024..=64 * 1024 * 1024).contains(&max_bytes)
            || [after, exact].into_iter().flatten().any(|s| !id(s))
            || matches!(query, ModelReadQuery::Applications { model_id: Some(s) } if !id(s))
        {
            return Err(ManagementError::Invalid);
        }
        // All SQL fragments are protocol-owned constants. IDs, paging state,
        // fixture mode and memory budgets are bound parameters.
        let (from, key, application, active, ordering, after_clause, model) = match query {
            ModelReadQuery::Catalog => (
                "openmis_control.catalog_release r",
                "r.id",
                "NULL::jsonb",
                "EXISTS(SELECT 1 FROM openmis_control.model_scope s JOIN openmis_control.model_application x ON x.installation_id=s.installation_id AND s.revision='application:'||x.id WHERE s.installation_id=r.installation_id AND x.catalog_release_id=r.id)",
                "r.id",
                "r.id>$1",
                None,
            ),
            ModelReadQuery::Models => (
                "openmis_control.model_scope s JOIN openmis_control.model_application a ON a.installation_id=s.installation_id AND s.revision='application:'||a.id JOIN openmis_control.catalog_release r ON r.installation_id=a.installation_id AND r.id=a.catalog_release_id",
                "a.model_id",
                "a.document",
                "true",
                "a.model_id",
                "a.model_id>$1",
                None,
            ),
            ModelReadQuery::Applications { model_id } => (
                "openmis_control.model_application a JOIN openmis_control.catalog_release r ON r.installation_id=a.installation_id AND r.id=a.catalog_release_id",
                "a.id",
                "a.document",
                "false",
                "a.decided_at,a.id",
                "(a.decided_at,a.id)>(SELECT x.decided_at,x.id FROM openmis_control.model_application x WHERE x.installation_id=a.installation_id AND x.id=$1)",
                model_id.as_deref(),
            ),
        };
        let filter = if matches!(query, ModelReadQuery::Applications { .. }) {
            "($6::text IS NULL OR a.model_id=$6)"
        } else {
            "$6::text IS NULL"
        };
        let sql = format!(
            "WITH items AS (SELECT jsonb_build_object('key',{key},'release',r.metadata,'required_capabilities',r.required_capabilities,'application',{application},'active',{active}) AS item,row_number() OVER(ORDER BY {ordering}) AS ordinal FROM {from} JOIN openmis_control.catalog_manifest m ON m.installation_id=r.installation_id AND m.revision=r.manifest_revision WHERE r.installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) AND ($1::text IS NULL OR {after_clause}) AND ($2::text IS NULL OR {key}=$2) AND ($4 OR NOT coalesce((m.snapshot->>'fixture_only')::boolean,(r.metadata->'reviewed_origin'->>'fixture_only')::boolean,true)) AND {filter} ORDER BY {ordering} LIMIT $3) SELECT CASE WHEN sum(octet_length(item::text)) OVER() <= $5 THEN item END FROM items ORDER BY ordinal"
        );
        let rows: Vec<Option<Value>> = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
            .bind(after)
            .bind(exact)
            .bind(i64::from(limit))
            .bind(include_fixtures)
            .bind(max_bytes as i64)
            .bind(model)
            .fetch_all(&self.pool)
            .await
            .map_err(failure)?;
        rows.into_iter()
            .map(|row| {
                serde_json::from_value(row.ok_or(ManagementError::Capacity)?)
                    .map_err(|_| ManagementError::Unavailable)
            })
            .collect()
    }
}
