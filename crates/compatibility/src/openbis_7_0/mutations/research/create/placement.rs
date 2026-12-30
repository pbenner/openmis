use super::*;
use openmis_domain::authorization::AccessContext;

pub(in crate::openbis_7_0::mutations::research) struct Target {
    pub scope: Resource,
    pub space: Option<i64>,
    pub project: Option<i64>,
    pub collection: Option<i64>,
    pub object: Option<i64>,
    pub container: Option<i64>,
    pub store: Option<i64>,
    pub identifier_prefix: String,
    pub touched: Vec<(RecordKind, i64, String)>,
    guards: Vec<(RecordKind, i64, &'static str)>,
}
pub(in crate::openbis_7_0::mutations::research) async fn resolve(
    c: &mut PgConnection,
    context: &AccessContext,
    now: i64,
    command: &ResearchCreation,
) -> Result<Target, MutationError> {
    let parent = match &command.kind {
        CreationKind::Collection { project } => Some((RecordKind::Projects, project.clone())),
        CreationKind::Object { placement, .. } => match placement {
            CreatePlacement::Shared => None,
            CreatePlacement::Space(id) => Some((RecordKind::Spaces, id.clone())),
            CreatePlacement::Project(id) => Some((RecordKind::Projects, id.clone())),
            CreatePlacement::Collection(id) => Some((RecordKind::Collections, id.clone())),
        },
        CreationKind::ContainerDataset { owner, .. }
        | CreationKind::PhysicalDataset { owner, .. } => Some(match owner {
            DatasetOwner::Object(id) => (RecordKind::Objects, id.clone()),
            DatasetOwner::Collection(id) => (RecordKind::Collections, id.clone()),
        }),
    };
    let mut identities: BTreeSet<_> = parent.iter().cloned().collect();
    if let CreationKind::Object {
        container: Some(id),
        ..
    } = &command.kind
    {
        identities.insert((RecordKind::Objects, id.clone()));
    }
    for value in command.properties.values().flat_map(|p| &p.values) {
        if let ScalarValue::Object(id) = value {
            identities.insert((RecordKind::Objects, id.clone()));
        }
    }
    // Dataset ownership carries the object's collection too. Discover it before
    // acquiring all row locks, then repeat the exact placement after locking.
    let mut owner_collection = None;
    if let Some((RecordKind::Objects, id)) = &parent {
        locking::visible(c, context, now, RecordKind::Objects, id).await?;
        owner_collection=sqlx::query_scalar::<_,Option<String>>("SELECT e.perm_id FROM samples_all s LEFT JOIN experiments_all e ON e.id=s.expe_id WHERE s.perm_id=$1").bind(id).fetch_one(&mut *c).await.map_err(database_error)?;
        if let Some(id) = &owner_collection {
            identities.insert((RecordKind::Collections, id.clone()));
        }
    }
    let heads = locking::records(c, context, now, &identities, &BTreeSet::new()).await?;
    let parent = parent
        .as_ref()
        .map(|(kind, id)| {
            heads
                .iter()
                .find(|h| h.kind == *kind && h.id == *id)
                .ok_or(MutationError::Changed)
        })
        .transpose()?;
    let mut target = Target {
        scope: Resource {
            space_id: None,
            project_id: None,
            is_internal: false,
        },
        space: None,
        project: None,
        collection: None,
        object: None,
        container: None,
        store: None,
        identifier_prefix: "/".into(),
        touched: Vec::new(),
        guards: Vec::new(),
    };
    if let Some(head) = parent {
        if head.scope.is_internal {
            return Err(MutationError::Protected);
        }
        target.scope = head.scope.clone();
        target.space = head
            .scope
            .space_id
            .as_ref()
            .map(|k| k.parse())
            .transpose()
            .map_err(|_| MutationError::Unavailable)?;
        target.project = head
            .scope
            .project_id
            .as_ref()
            .map(|k| k.parse())
            .transpose()
            .map_err(|_| MutationError::Unavailable)?;
        if head.kind == RecordKind::Collections {
            target.collection = Some(head.technical_id);
        }
        if head.kind == RecordKind::Objects {
            target.object = Some(head.technical_id);
            let current:Option<String>=sqlx::query_scalar("SELECT e.perm_id FROM samples_all s LEFT JOIN experiments_all e ON e.id=s.expe_id WHERE s.id=$1").bind(head.technical_id).fetch_one(&mut *c).await.map_err(database_error)?;
            if current != owner_collection {
                return Err(MutationError::Changed);
            }
            if let Some(id) = current {
                target.collection = Some(
                    heads
                        .iter()
                        .find(|h| h.kind == RecordKind::Collections && h.id == id)
                        .ok_or(MutationError::Changed)?
                        .technical_id,
                );
            }
        }
    }
    match &command.kind {
        CreationKind::Collection { .. } => {
            target.guards.push((
                RecordKind::Projects,
                target.project.ok_or(MutationError::Invalid)?,
                "frozen_for_exp",
            ));
        }
        CreationKind::Object { .. } => {
            if let Some(space) = target.space {
                target
                    .guards
                    .push((RecordKind::Spaces, space, "frozen_for_samp"));
                let code: String = sqlx::query_scalar("SELECT code FROM spaces WHERE id=$1")
                    .bind(space)
                    .fetch_one(&mut *c)
                    .await
                    .map_err(database_error)?;
                target.identifier_prefix.push_str(&code);
                target.identifier_prefix.push('/');
            }
            if let Some(project) = target.project {
                target
                    .guards
                    .push((RecordKind::Projects, project, "frozen_for_samp"));
                let (code, id): (String, String) =
                    sqlx::query_as("SELECT code,perm_id FROM projects WHERE id=$1")
                        .bind(project)
                        .fetch_one(&mut *c)
                        .await
                        .map_err(database_error)?;
                target.identifier_prefix.push_str(&code);
                target.identifier_prefix.push('/');
                target.touched.push((RecordKind::Projects, project, id));
            }
            if let Some(collection) = target.collection {
                target
                    .guards
                    .push((RecordKind::Collections, collection, "frozen_for_samp"));
                let id: String =
                    sqlx::query_scalar("SELECT perm_id FROM experiments_all WHERE id=$1")
                        .bind(collection)
                        .fetch_one(&mut *c)
                        .await
                        .map_err(database_error)?;
                target
                    .touched
                    .push((RecordKind::Collections, collection, id));
            }
        }
        CreationKind::ContainerDataset { datastore, .. }
        | CreationKind::PhysicalDataset { datastore, .. } => {
            for (kind, key) in [
                (RecordKind::Objects, target.object),
                (RecordKind::Collections, target.collection),
            ] {
                if let Some(key) = key {
                    target.guards.push((kind, key, "frozen_for_data"));
                    let id: String = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
                        "SELECT perm_id FROM {} WHERE id=$1",
                        locking::table(kind)
                    )))
                    .bind(key)
                    .fetch_one(&mut *c)
                    .await
                    .map_err(database_error)?;
                    target.touched.push((kind, key, id));
                }
            }
            sqlx::query("LOCK TABLE data_stores IN SHARE MODE NOWAIT")
                .execute(&mut *c)
                .await
                .map_err(database_error)?;
            target.store = Some(
                sqlx::query_scalar("SELECT id FROM data_stores WHERE code=$1")
                    .bind(datastore)
                    .fetch_optional(&mut *c)
                    .await
                    .map_err(database_error)?
                    .ok_or(MutationError::NotFound)?,
            );
        }
    }
    if let CreationKind::Object {
        container: Some(id),
        ..
    } = &command.kind
    {
        let container = heads
            .iter()
            .find(|h| h.kind == RecordKind::Objects && h.id == *id)
            .ok_or(MutationError::Changed)?;
        if container.scope.is_internal {
            return Err(MutationError::Protected);
        }
        let code: String = sqlx::query_scalar("SELECT code FROM samples_all WHERE id=$1")
            .bind(container.technical_id)
            .fetch_one(&mut *c)
            .await
            .map_err(database_error)?;
        target.container = Some(container.technical_id);
        target.identifier_prefix.push_str(&code);
        target.identifier_prefix.push(':');
        target.guards.push((
            RecordKind::Objects,
            container.technical_id,
            "frozen_for_comp",
        ));
        target.touched.push((
            RecordKind::Objects,
            container.technical_id,
            container.id.clone(),
        ));
    }
    locking::changed_parents(c, &target.touched).await?;
    target.recheck(c).await?;
    Ok(target)
}
impl Target {
    pub async fn project_destination(
        c: &mut PgConnection,
        context: &AccessContext,
        now: i64,
        root: &query::Head,
        space: &str,
    ) -> Result<Self, MutationError> {
        let identities = BTreeSet::from([(RecordKind::Spaces, space.to_owned())]);
        let heads = locking::records(c, context, now, &identities, &BTreeSet::new()).await?;
        let head = heads.first().ok_or(MutationError::NotFound)?;
        let target = Self {
            scope: Resource {
                space_id: Some(head.technical_id.to_string()),
                project_id: Some(root.technical_id.to_string()),
                is_internal: false,
            },
            space: Some(head.technical_id),
            project: Some(root.technical_id),
            collection: None,
            object: None,
            container: None,
            store: None,
            identifier_prefix: "/".into(),
            touched: Vec::new(),
            guards: vec![(RecordKind::Spaces, head.technical_id, "frozen_for_proj")],
        };
        target.recheck(c).await?;
        Ok(target)
    }
    pub async fn recheck(&self, c: &mut PgConnection) -> Result<(), MutationError> {
        for (kind, key, guard) in &self.guards {
            let deleted = if matches!(kind, RecordKind::Objects | RecordKind::Collections) {
                "del_id IS NOT NULL"
            } else {
                "false"
            };
            let row: (bool, bool) = sqlx::query_as(sqlx::AssertSqlSafe(format!(
                "SELECT {guard},{deleted} FROM {} WHERE id=$1",
                locking::table(*kind)
            )))
            .bind(key)
            .fetch_one(&mut *c)
            .await
            .map_err(database_error)?;
            if row.1 {
                return Err(MutationError::NotFound);
            }
            if row.0 {
                return Err(MutationError::Protected);
            }
        }
        Ok(())
    }
    pub async fn duplicate(
        &self,
        c: &mut PgConnection,
        kind: EntityKind,
        code: &str,
        type_key: i64,
        subcode_unique: bool,
    ) -> Result<(), MutationError> {
        let exists:bool=match kind {
            EntityKind::Collection=>sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM experiments_all WHERE proj_id=$1 AND code=$2)").bind(self.project).bind(code).fetch_one(c).await,
            EntityKind::Object=>sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM samples_all WHERE code=$1 AND space_id IS NOT DISTINCT FROM $2 AND proj_id IS NOT DISTINCT FROM $3 AND (samp_id_part_of IS NOT DISTINCT FROM $4 OR ($5 AND saty_id=$6)))").bind(code).bind(self.space).bind(self.project).bind(self.container).bind(subcode_unique).bind(type_key).fetch_one(c).await,
            EntityKind::Dataset=>sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM data_all WHERE code=$1)").bind(code).fetch_one(c).await,
        }.map_err(database_error)?;
        if exists {
            Err(MutationError::Conflict)
        } else {
            Ok(())
        }
    }
}
