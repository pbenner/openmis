use super::super::{MutationError, database_error, locking};
use crate::openbis_7_0::{
    lifecycle::{DeletionGraph, LifecycleNode, LifecycleSelection},
    records::{RecordKind, query},
};
use serde_json::Value;
use sqlx::PgConnection;
use std::collections::{BTreeMap, BTreeSet};

pub(super) type Key = (RecordKind, i64);
pub(super) const RESEARCH: [RecordKind; 3] = [
    RecordKind::Collections,
    RecordKind::Objects,
    RecordKind::Datasets,
];
pub(super) struct State {
    pub rows: BTreeMap<Key, Value>,
    pub selection: LifecycleSelection,
    pub touched: BTreeSet<Key>,
    pub sample_edges: Vec<Value>,
    pub dataset_edges: Vec<Value>,
    pub deletion: Option<i64>,
}
pub(super) async fn locks(c: &mut PgConnection) -> Result<(), MutationError> {
    // The pinned profile uses nonblocking table locks for cascade phantoms.
    // Discovery itself is local and bounded; no installation-wide table scan is
    // used. Other record writers either wait outside admission or return Busy.
    sqlx::query("LOCK TABLE spaces,projects,experiments_all,samples_all,data_all,sample_relationships_all,data_set_relationships_all,metaproject_assignments_all,deletions IN SHARE ROW EXCLUSIVE MODE NOWAIT")
        .execute(&mut *c).await.map_err(database_error)?;
    sqlx::query("LOCK TABLE relationship_types,external_data,link_data,content_copies,attachments,experiment_properties,sample_properties,data_set_properties IN SHARE MODE NOWAIT")
        .execute(c).await.map_err(database_error)?;
    Ok(())
}
pub(super) fn optional(row: &Value, name: &str) -> Option<i64> {
    row[name].as_i64()
}
pub(super) fn public_id(kind: RecordKind, row: &Value) -> Result<&str, MutationError> {
    row[if matches!(kind, RecordKind::Spaces | RecordKind::Datasets) {
        "code"
    } else {
        "perm_id"
    }]
    .as_str()
    .ok_or(MutationError::Unsupported)
}
async fn bounded_rows(
    c: &mut PgConnection,
    sql: String,
    keys: &[i64],
    limit: i64,
) -> Result<Vec<Value>, MutationError> {
    // All callers construct SQL from release-owned identifiers. Count and size
    // the bounded selection before transferring native JSON to the application.
    let (count, bytes): (i64, i64) = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT count(*)::bigint,coalesce(sum(octet_length(value::text)),0)::bigint FROM ({sql}) bounded")))
        .bind(keys).fetch_one(&mut *c).await.map_err(database_error)?;
    if count > limit || bytes > 8_388_608 {
        return Err(MutationError::Unsupported);
    }
    sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
        .bind(keys)
        .fetch_all(c)
        .await
        .map_err(database_error)
}
async fn select(
    c: &mut PgConnection,
    kind: RecordKind,
    filter: &'static str,
    keys: &[i64],
) -> Result<Vec<Value>, MutationError> {
    bounded_rows(
        c,
        format!(
            "SELECT to_jsonb(r) AS value FROM {} r WHERE {filter} ORDER BY id LIMIT 4097",
            locking::table(kind)
        ),
        keys,
        4096,
    )
    .await
}

fn merge(
    rows: &mut BTreeMap<Key, Value>,
    kind: RecordKind,
    values: Vec<Value>,
) -> Result<(), MutationError> {
    for row in values {
        let key = optional(&row, "id").ok_or(MutationError::Unsupported)?;
        rows.insert((kind, key), row);
    }
    if rows.len() > 4096 || rows.values().map(|r| r.to_string().len()).sum::<usize>() > 8_388_608 {
        return Err(MutationError::Unsupported);
    }
    Ok(())
}
fn keys(rows: &BTreeMap<Key, Value>, kind: RecordKind) -> Vec<i64> {
    rows.keys()
        .filter(|(k, _)| *k == kind)
        .map(|(_, id)| *id)
        .collect()
}
async fn edges(
    c: &mut PgConnection,
    kind: RecordKind,
    keys: &[i64],
) -> Result<Vec<Value>, MutationError> {
    let (table, parent, child) = match kind {
        RecordKind::Objects => (
            "sample_relationships_all",
            "sample_id_parent",
            "sample_id_child",
        ),
        RecordKind::Datasets => (
            "data_set_relationships_all",
            "data_id_parent",
            "data_id_child",
        ),
        _ => return Err(MutationError::Invalid),
    };
    bounded_rows(c, format!(
        "SELECT to_jsonb(r)||jsonb_build_object('relationship_code',t.code,'relationship_internal',t.is_managed_internally) AS value FROM {table} r JOIN relationship_types t ON t.id=r.relationship_id WHERE {parent}=ANY($1) OR {child}=ANY($1) ORDER BY {parent},{child},relationship_id LIMIT 65537"), keys,65536).await
}
impl State {
    pub async fn single(c: &mut PgConnection, head: &query::Head) -> Result<Self, MutationError> {
        let key = (head.kind, head.technical_id);
        let mut rows = BTreeMap::new();
        merge(
            &mut rows,
            head.kind,
            select(c, head.kind, "id=ANY($1)", &[key.1]).await?,
        )?;
        if rows.get(&key).is_none_or(|r| !r["del_id"].is_null()) {
            return Err(MutationError::Conflict);
        }
        Ok(Self {
            rows,
            selection: LifecycleSelection {
                roots: BTreeSet::from([key]),
                members: BTreeSet::from([key]),
            },
            touched: BTreeSet::new(),
            sample_edges: Vec::new(),
            dataset_edges: Vec::new(),
            deletion: None,
        })
    }
    pub async fn discover(
        c: &mut PgConnection,
        head: &query::Head,
        restore: bool,
    ) -> Result<Self, MutationError> {
        if !RESEARCH.contains(&head.kind) {
            return Err(MutationError::Unsupported);
        }
        let root = (head.kind, head.technical_id);
        let mut rows = BTreeMap::new();
        merge(
            &mut rows,
            head.kind,
            select(c, head.kind, "id=ANY($1)", &[root.1]).await?,
        )?;
        let deletion = optional(rows.get(&root).ok_or(MutationError::Changed)?, "del_id");
        if restore != deletion.is_some() {
            return Err(MutationError::Conflict);
        }
        if let Some(deletion) = deletion {
            for kind in RESEARCH {
                merge(
                    &mut rows,
                    kind,
                    select(c, kind, "del_id=ANY($1)", &[deletion]).await?,
                )?;
            }
        } else {
            if head.kind == RecordKind::Collections {
                merge(
                    &mut rows,
                    RecordKind::Objects,
                    select(c, RecordKind::Objects, "expe_id=ANY($1)", &[root.1]).await?,
                )?;
                merge(
                    &mut rows,
                    RecordKind::Datasets,
                    select(c, RecordKind::Datasets, "expe_id=ANY($1)", &[root.1]).await?,
                )?;
            }
            if head.kind != RecordKind::Datasets {
                // Include one extra level to reject unverified nested containers.
                for _ in 0..2 {
                    let ids = keys(&rows, RecordKind::Objects);
                    merge(
                        &mut rows,
                        RecordKind::Objects,
                        select(c, RecordKind::Objects, "samp_id_part_of=ANY($1)", &ids).await?,
                    )?;
                }
                let ids = keys(&rows, RecordKind::Objects);
                merge(
                    &mut rows,
                    RecordKind::Datasets,
                    select(c, RecordKind::Datasets, "samp_id=ANY($1)", &ids).await?,
                )?;
            }
            // Both directions are required: a candidate may have another
            // container outside the requested ownership subtree.
            loop {
                let ids = keys(&rows, RecordKind::Datasets);
                let related = edges(c, RecordKind::Datasets, &ids).await?;
                let mut missing = BTreeSet::new();
                for edge in related.iter().filter(|r| {
                    r["del_id"].is_null() && r["relationship_code"] == "CONTAINER_COMPONENT"
                }) {
                    for column in ["data_id_parent", "data_id_child"] {
                        let key = optional(edge, column).ok_or(MutationError::Unsupported)?;
                        if !rows.contains_key(&(RecordKind::Datasets, key)) {
                            missing.insert(key);
                        }
                    }
                }
                if missing.is_empty() {
                    break;
                }
                merge(
                    &mut rows,
                    RecordKind::Datasets,
                    select(
                        c,
                        RecordKind::Datasets,
                        "id=ANY($1)",
                        &missing.into_iter().collect::<Vec<_>>(),
                    )
                    .await?,
                )?;
            }
        }
        let sample_edges = edges(c, RecordKind::Objects, &keys(&rows, RecordKind::Objects)).await?;
        let dataset_edges =
            edges(c, RecordKind::Datasets, &keys(&rows, RecordKind::Datasets)).await?;
        let nodes = rows
            .iter()
            .map(|(&(kind, key), r)| LifecycleNode {
                kind,
                key,
                deletion: optional(r, "del_id"),
                original_deletion: optional(r, "orig_del"),
                collection: optional(r, "expe_id"),
                object: optional(r, "samp_id"),
                container_object: optional(r, "samp_id_part_of"),
            })
            .collect();
        // Restore does not perform cascade discovery. Its complete membership is
        // defined by del_id; neighboring live component edges are irrelevant.
        let components = if restore {
            Vec::new()
        } else {
            dataset_edges
                .iter()
                .filter(|r| {
                    r["del_id"].is_null() && r["relationship_code"] == "CONTAINER_COMPONENT"
                })
                .map(|r| {
                    Ok((
                        optional(r, "data_id_parent").ok_or(MutationError::Unsupported)?,
                        optional(r, "data_id_child").ok_or(MutationError::Unsupported)?,
                    ))
                })
                .collect::<Result<Vec<_>, MutationError>>()?
        };
        let graph = DeletionGraph::new(nodes, components)?;
        let selection = if let Some(deletion) = deletion {
            graph.restore(deletion)?
        } else {
            graph.delete(root)?
        };
        if selection.roots.is_empty() {
            return Err(MutationError::Unsupported);
        }
        let mut result = Self {
            rows,
            selection,
            touched: BTreeSet::new(),
            sample_edges,
            dataset_edges,
            deletion,
        };
        result.related(c, restore).await?;
        Ok(result)
    }
    async fn related(&mut self, c: &mut PgConnection, restore: bool) -> Result<(), MutationError> {
        let sources = if restore {
            &self.selection.roots
        } else {
            &self.selection.members
        };
        for &(kind, key) in sources {
            let r = &self.rows[&(kind, key)];
            let parents: &[(RecordKind, &str)] = match kind {
                RecordKind::Collections => &[(RecordKind::Projects, "proj_id")],
                RecordKind::Objects => &[
                    (RecordKind::Collections, "expe_id"),
                    (RecordKind::Objects, "samp_id_part_of"),
                ],
                RecordKind::Datasets => &[
                    (RecordKind::Collections, "expe_id"),
                    (RecordKind::Objects, "samp_id"),
                ],
                _ => &[],
            };
            for &(kind, column) in parents {
                if let Some(id) = optional(r, column) {
                    self.touched.insert((kind, id));
                }
            }
            if !restore
                && kind == RecordKind::Objects
                && self.selection.roots.contains(&(kind, key))
                && let Some(id) = optional(r, "proj_id")
            {
                self.touched.insert((RecordKind::Projects, id));
            }
            let (edges, parent, child) = match kind {
                RecordKind::Objects => (&self.sample_edges, "sample_id_parent", "sample_id_child"),
                RecordKind::Datasets => (&self.dataset_edges, "data_id_parent", "data_id_child"),
                _ => continue,
            };
            for edge in edges {
                let visible = if restore {
                    edge["del_id"].is_null() || optional(edge, "del_id") == self.deletion
                } else {
                    edge["del_id"].is_null()
                };
                if !visible {
                    continue;
                }
                let p = optional(edge, parent).ok_or(MutationError::Unsupported)?;
                let ch = optional(edge, child).ok_or(MutationError::Unsupported)?;
                let code = edge["relationship_code"]
                    .as_str()
                    .ok_or(MutationError::Unsupported)?;
                // Native sample parents filter PARENT_CHILD; child relationships
                // include all kinds. Dataset containers are touched, components
                // are touched only when also connected by PARENT_CHILD.
                if ch == key
                    && (code == "PARENT_CHILD"
                        || kind == RecordKind::Datasets && code == "CONTAINER_COMPONENT")
                {
                    self.touched.insert((kind, p));
                }
                if p == key && (kind == RecordKind::Objects || code == "PARENT_CHILD") {
                    self.touched.insert((kind, ch));
                }
            }
        }
        for kind in [
            RecordKind::Projects,
            RecordKind::Collections,
            RecordKind::Objects,
            RecordKind::Datasets,
        ] {
            let missing: Vec<_> = self
                .touched
                .iter()
                .filter(|(k, id)| *k == kind && !self.rows.contains_key(&(*k, *id)))
                .map(|(_, id)| *id)
                .collect();
            merge(
                &mut self.rows,
                kind,
                select(c, kind, "id=ANY($1)", &missing).await?,
            )?;
        }
        Ok(())
    }
    pub async fn fingerprint(&self, c: &mut PgConnection) -> Result<Vec<Value>, MutationError> {
        let mut out = Vec::new();
        for kind in [
            RecordKind::Spaces,
            RecordKind::Projects,
            RecordKind::Collections,
            RecordKind::Objects,
            RecordKind::Datasets,
        ] {
            out.extend(select(c, kind, "id=ANY($1)", &keys(&self.rows, kind)).await?);
        }
        out.extend(
            edges(
                c,
                RecordKind::Objects,
                &keys(&self.rows, RecordKind::Objects),
            )
            .await?,
        );
        out.extend(
            edges(
                c,
                RecordKind::Datasets,
                &keys(&self.rows, RecordKind::Datasets),
            )
            .await?,
        );
        for (table, column, kind) in [
            ("experiment_properties", "expe_id", RecordKind::Collections),
            ("sample_properties", "samp_id", RecordKind::Objects),
            ("data_set_properties", "ds_id", RecordKind::Datasets),
            ("external_data", "id", RecordKind::Datasets),
            ("link_data", "id", RecordKind::Datasets),
            ("content_copies", "data_id", RecordKind::Datasets),
        ] {
            let values=bounded_rows(c,format!("SELECT to_jsonb(r) AS value FROM {table} r WHERE {column}=ANY($1) ORDER BY id LIMIT 65537"),&keys(&self.rows,kind),65536).await?;
            out.extend(values);
        }
        let meta:Vec<Value>=sqlx::query_scalar("SELECT to_jsonb(r) FROM metaproject_assignments_all r WHERE expe_id=ANY($1) OR samp_id=ANY($2) OR data_id=ANY($3) ORDER BY id LIMIT 65537")
            .bind(keys(&self.rows,RecordKind::Collections)).bind(keys(&self.rows,RecordKind::Objects)).bind(keys(&self.rows,RecordKind::Datasets))
            .fetch_all(&mut *c).await.map_err(database_error)?;
        if meta.len() > 65536 {
            return Err(MutationError::Unsupported);
        }
        out.extend(meta);
        let spaces = keys(&self.rows, RecordKind::Spaces);
        let projects = keys(&self.rows, RecordKind::Projects);
        let roles:Vec<Value>=sqlx::query_scalar("SELECT to_jsonb(r) FROM role_assignments r WHERE space_id=ANY($1) OR project_id=ANY($2) ORDER BY id LIMIT 65537")
            .bind(&spaces).bind(projects).fetch_all(&mut *c).await.map_err(database_error)?;
        let defaults:Vec<Value>=sqlx::query_scalar("SELECT jsonb_build_object('person',id,'default_space',space_id) FROM persons WHERE space_id=ANY($1) ORDER BY id LIMIT 65537")
            .bind(spaces).fetch_all(&mut *c).await.map_err(database_error)?;
        if roles.len() > 65536 || defaults.len() > 65536 {
            return Err(MutationError::Unsupported);
        }
        out.extend(roles);
        out.extend(defaults);
        if out.iter().map(|r| r.to_string().len()).sum::<usize>() > 16_777_216 {
            return Err(MutationError::Unsupported);
        }
        Ok(out)
    }
}
