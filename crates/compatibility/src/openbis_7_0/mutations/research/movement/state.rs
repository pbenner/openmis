use super::*;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) struct Placement {
    pub space: Option<i64>,
    pub project: Option<i64>,
    pub collection: Option<i64>,
    pub object: Option<i64>,
    pub container: Option<i64>,
    pub identifier: Option<String>,
}
pub(super) struct RowChange {
    pub head: query::Head,
    pub before: Placement,
    pub after: Placement,
}
impl Placement {
    pub async fn load(c: &mut PgConnection, head: &query::Head) -> Result<Self, MutationError> {
        let query = match head.kind {
            RecordKind::Projects => {
                "SELECT space_id,id AS proj_id,NULL::bigint AS expe_id,NULL::bigint AS samp_id,NULL::bigint AS samp_id_part_of,NULL::text AS sample_identifier FROM projects WHERE id=$1"
            }
            RecordKind::Collections => {
                "SELECT p.space_id,e.proj_id,NULL::bigint AS expe_id,NULL::bigint AS samp_id,NULL::bigint AS samp_id_part_of,NULL::text AS sample_identifier FROM experiments_all e JOIN projects p ON p.id=e.proj_id WHERE e.id=$1"
            }
            RecordKind::Objects => {
                "SELECT space_id,proj_id,expe_id,NULL::bigint AS samp_id,samp_id_part_of,sample_identifier FROM samples_all WHERE id=$1"
            }
            RecordKind::Datasets => {
                "SELECT coalesce(s.space_id,p.space_id) AS space_id,coalesce(s.proj_id,e.proj_id) AS proj_id,d.expe_id,d.samp_id,NULL::bigint AS samp_id_part_of,NULL::text AS sample_identifier FROM data_all d LEFT JOIN samples_all s ON s.id=d.samp_id LEFT JOIN experiments_all e ON e.id=d.expe_id LEFT JOIN projects p ON p.id=e.proj_id WHERE d.id=$1"
            }
            _ => return Err(MutationError::Invalid),
        };
        let r = sqlx::query(query)
            .bind(head.technical_id)
            .fetch_one(c)
            .await
            .map_err(database_error)?;
        Ok(Self {
            space: r.get("space_id"),
            project: r.get("proj_id"),
            collection: r.get("expe_id"),
            object: r.get("samp_id"),
            container: r.get("samp_id_part_of"),
            identifier: r.get("sample_identifier"),
        })
    }
    pub fn destination(&self, kind: RecordKind, target: &Target) -> Result<Self, MutationError> {
        let mut after = self.clone();
        after.space = target.space;
        after.project = target.project;
        match kind {
            RecordKind::Projects => {}
            RecordKind::Collections => {}
            RecordKind::Objects => {
                after.collection = target.collection;
            }
            RecordKind::Datasets => {
                after.collection = target.collection;
                after.object = target.object;
            }
            _ => return Err(MutationError::Invalid),
        }
        Ok(after)
    }
}
impl RowChange {
    pub fn changed(&self) -> bool {
        match self.head.kind {
            RecordKind::Projects => self.before.space != self.after.space,
            RecordKind::Collections => self.before.project != self.after.project,
            RecordKind::Objects => self.before != self.after,
            RecordKind::Datasets => {
                self.before.object != self.after.object
                    || self.before.collection != self.after.collection
            }
            _ => false,
        }
    }
    pub fn collect_parents(
        &self,
        touched: &mut BTreeSet<(RecordKind, i64)>,
        guards: &mut BTreeSet<(RecordKind, i64, &'static str)>,
    ) {
        let mut add = |kind, before, after, guard, modify| {
            if before != after {
                for key in [before, after].into_iter().flatten() {
                    guards.insert((kind, key, guard));
                    if modify {
                        touched.insert((kind, key));
                    }
                }
            }
        };
        match self.head.kind {
            RecordKind::Projects => add(
                RecordKind::Spaces,
                self.before.space,
                self.after.space,
                "frozen_for_proj",
                false,
            ),
            RecordKind::Collections => add(
                RecordKind::Projects,
                self.before.project,
                self.after.project,
                "frozen_for_exp",
                true,
            ),
            RecordKind::Objects => {
                add(
                    RecordKind::Spaces,
                    self.before.space,
                    self.after.space,
                    "frozen_for_samp",
                    false,
                );
                add(
                    RecordKind::Projects,
                    self.before.project,
                    self.after.project,
                    "frozen_for_samp",
                    true,
                );
                add(
                    RecordKind::Collections,
                    self.before.collection,
                    self.after.collection,
                    "frozen_for_samp",
                    true,
                );
            }
            RecordKind::Datasets => {
                add(
                    RecordKind::Objects,
                    self.before.object,
                    self.after.object,
                    "frozen_for_data",
                    true,
                );
                add(
                    RecordKind::Collections,
                    self.before.collection,
                    self.after.collection,
                    "frozen_for_data",
                    true,
                );
            }
            _ => {}
        }
    }
    pub async fn apply(
        &self,
        c: &mut PgConnection,
        actor: i64,
        increment_version: bool,
        touch_attribution: bool,
    ) -> Result<(), MutationError> {
        if !self.changed() {
            return Ok(());
        }
        let count = match self.head.kind {
            RecordKind::Projects => sqlx::query("UPDATE projects SET space_id=$2 WHERE id=$1").bind(self.head.technical_id).bind(self.after.space).execute(&mut *c).await,
            RecordKind::Collections => sqlx::query("UPDATE experiments_all SET proj_id=$2,version=CASE WHEN $3 THEN version+1 ELSE version END,pers_id_modifier=$4,modification_timestamp=current_timestamp WHERE id=$1").bind(self.head.technical_id).bind(self.after.project).bind(increment_version).bind(actor).execute(&mut *c).await,
            RecordKind::Objects => sqlx::query("UPDATE samples_all SET space_id=$2,proj_id=$3,expe_id=$4,sample_identifier=$5,version=CASE WHEN $6 THEN version+1 ELSE version END,pers_id_modifier=CASE WHEN $8 THEN $7 ELSE pers_id_modifier END,modification_timestamp=CASE WHEN $8 THEN current_timestamp ELSE modification_timestamp END WHERE id=$1").bind(self.head.technical_id).bind(self.after.space).bind(self.after.project).bind(self.after.collection).bind(&self.after.identifier).bind(increment_version).bind(actor).bind(touch_attribution).execute(&mut *c).await,
            RecordKind::Datasets => sqlx::query("UPDATE data_all SET samp_id=$2,expe_id=$3,version=CASE WHEN $4 THEN version+1 ELSE version END,pers_id_modifier=$5,modification_timestamp=current_timestamp WHERE id=$1").bind(self.head.technical_id).bind(self.after.object).bind(self.after.collection).bind(increment_version).bind(actor).execute(&mut *c).await,
            _ => return Err(MutationError::Invalid),
        }.map_err(database_error)?.rows_affected();
        if count != 1 {
            return Err(MutationError::Changed);
        }
        Ok(())
    }
}
pub(super) async fn descendants(
    c: &mut PgConnection,
    head: &query::Head,
) -> Result<Vec<(RecordKind, String)>, MutationError> {
    let queries: &[(RecordKind, &str)] = match head.kind {
        RecordKind::Projects => &[
            (
                RecordKind::Collections,
                "SELECT perm_id FROM experiments_all WHERE proj_id=$1 ORDER BY id LIMIT 4097",
            ),
            (
                RecordKind::Objects,
                "SELECT perm_id FROM samples_all WHERE proj_id=$1 ORDER BY id LIMIT 4097",
            ),
            (
                RecordKind::Datasets,
                "SELECT d.code FROM data_all d LEFT JOIN samples_all s ON s.id=d.samp_id LEFT JOIN experiments_all e ON e.id=d.expe_id WHERE s.proj_id=$1 OR e.proj_id=$1 ORDER BY d.id LIMIT 4097",
            ),
        ],
        RecordKind::Objects => &[(
            RecordKind::Datasets,
            "SELECT code FROM data_all WHERE samp_id=$1 ORDER BY id LIMIT 4097",
        )],
        RecordKind::Collections => &[
            (
                RecordKind::Objects,
                "SELECT perm_id FROM samples_all WHERE expe_id=$1 ORDER BY id LIMIT 4097",
            ),
            (
                RecordKind::Datasets,
                "SELECT code FROM data_all WHERE expe_id=$1 ORDER BY id LIMIT 4097",
            ),
        ],
        RecordKind::Datasets => return Ok(Vec::new()),
        _ => return Err(MutationError::Invalid),
    };
    let mut identities = Vec::new();
    for (kind, query) in queries {
        let ids: Vec<String> = sqlx::query_scalar(*query)
            .bind(head.technical_id)
            .fetch_all(&mut *c)
            .await
            .map_err(database_error)?;
        identities.extend(ids.into_iter().map(|id| (*kind, id)));
        if identities.len() > 4096 {
            return Err(MutationError::Invalid);
        }
    }
    Ok(identities)
}
pub(super) async fn identifier(
    c: &mut PgConnection,
    head: &query::Head,
    location: &Placement,
) -> Result<String, MutationError> {
    let mut result = String::from("/");
    for (table, key) in [("spaces", location.space), ("projects", location.project)] {
        if let Some(key) = key {
            let code: String = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
                "SELECT code FROM {table} WHERE id=$1"
            )))
            .bind(key)
            .fetch_one(&mut *c)
            .await
            .map_err(database_error)?;
            result.push_str(&code);
            result.push('/');
        }
    }
    if let Some(container) = location.container {
        let code: String = sqlx::query_scalar("SELECT code FROM samples_all WHERE id=$1")
            .bind(container)
            .fetch_one(&mut *c)
            .await
            .map_err(database_error)?;
        result.push_str(&code);
        result.push(':');
    }
    let code: String = sqlx::query_scalar("SELECT code FROM samples_all WHERE id=$1")
        .bind(head.technical_id)
        .fetch_one(&mut *c)
        .await
        .map_err(database_error)?;
    result.push_str(&code);
    if result.chars().count() > 404 {
        return Err(MutationError::Invalid);
    }
    Ok(result)
}
pub(super) async fn check_duplicate(
    c: &mut PgConnection,
    change: &RowChange,
) -> Result<(), MutationError> {
    let exists: bool = match change.head.kind {
        RecordKind::Projects => sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM projects candidate JOIN projects current ON current.id=$1 WHERE candidate.id<>current.id AND candidate.code=current.code AND candidate.space_id=$2)").bind(change.head.technical_id).bind(change.after.space).fetch_one(&mut *c).await,
        RecordKind::Collections => sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM experiments_all candidate JOIN experiments_all current ON current.id=$1 WHERE candidate.id<>current.id AND candidate.code=current.code AND candidate.proj_id=$2)").bind(change.head.technical_id).bind(change.after.project).fetch_one(&mut *c).await,
        RecordKind::Objects => sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM samples_all candidate JOIN samples_all current ON current.id=$1 JOIN sample_types t ON t.id=current.saty_id WHERE candidate.id<>current.id AND candidate.code=current.code AND candidate.space_id IS NOT DISTINCT FROM $2 AND candidate.proj_id IS NOT DISTINCT FROM $3 AND (candidate.samp_id_part_of IS NOT DISTINCT FROM current.samp_id_part_of OR (t.is_subcode_unique AND candidate.saty_id=current.saty_id)))").bind(change.head.technical_id).bind(change.after.space).bind(change.after.project).fetch_one(&mut *c).await,
        RecordKind::Datasets => return Ok(()),
        _ => return Err(MutationError::Invalid),
    }.map_err(database_error)?;
    if exists {
        return Err(MutationError::Conflict);
    }
    Ok(())
}
pub(super) fn entity_kind(kind: RecordKind) -> Result<EntityKind, MutationError> {
    match kind {
        RecordKind::Collections => Ok(EntityKind::Collection),
        RecordKind::Objects => Ok(EntityKind::Object),
        RecordKind::Datasets => Ok(EntityKind::Dataset),
        _ => Err(MutationError::Invalid),
    }
}
pub(super) fn class(kind: RecordKind) -> Result<RecordClass, MutationError> {
    if kind == RecordKind::Projects {
        Ok(RecordClass::Project)
    } else {
        entity_kind(kind).map(record_class)
    }
}
