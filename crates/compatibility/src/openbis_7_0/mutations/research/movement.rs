//! Placement changes observed against the pinned native service. All changed
//! records and relationship parents remain locked through coordinator prepare.
mod state;
use super::*;
use create::placement::{self, Target};
use openmis_domain::authorization::AccessContext;
use state::{Placement, RowChange};

#[derive(Debug, Clone)]
pub enum Movement {
    Project { space: String },
    Collection { project: String },
    Object { placement: CreatePlacement },
    Dataset { owner: DatasetOwner },
}
pub(in crate::openbis_7_0::mutations) struct Plan {
    root: query::Head,
    target: Target,
    changes: Vec<RowChange>,
    touched: Vec<query::Head>,
    guards: Vec<(RecordKind, i64, &'static str)>,
    observed: Vec<(query::Head, String)>,
    rules: NativeMutationRules,
}
impl Plan {
    pub async fn prepare_in(
        c: &mut PgConnection,
        context: &AccessContext,
        now: i64,
        root: &query::Head,
        destination: &Movement,
        rules: &NativeMutationRules,
    ) -> Result<Self, MutationError> {
        let before = Placement::load(c, root).await?;
        let target = if let Movement::Project { space } = destination {
            if root.kind != RecordKind::Projects {
                return Err(MutationError::Invalid);
            }
            Target::project_destination(c, context, now, root, space).await?
        } else {
            let kind = match destination {
                Movement::Collection { project } if root.kind == RecordKind::Collections => {
                    CreationKind::Collection {
                        project: project.clone(),
                    }
                }
                Movement::Object { placement } if root.kind == RecordKind::Objects => {
                    CreationKind::Object {
                        placement: placement.clone(),
                        container: None,
                    }
                }
                Movement::Dataset { owner } if root.kind == RecordKind::Datasets => {
                    let datastore: String = sqlx::query_scalar("SELECT s.code FROM data_all d JOIN data_stores s ON s.id=d.dast_id WHERE d.id=$1").bind(root.technical_id).fetch_one(&mut *c).await.map_err(database_error)?;
                    CreationKind::ContainerDataset {
                        owner: owner.clone(),
                        datastore,
                    }
                }
                _ => return Err(MutationError::Invalid),
            };
            placement::resolve(
                c,
                context,
                now,
                &ResearchCreation {
                    kind,
                    code: None,
                    type_code: root.type_code.clone().ok_or(MutationError::Unsupported)?,
                    properties: Properties::new(),
                    metadata: Metadata::new(),
                },
            )
            .await?
        };
        let destination_context = project_scope(context, root, target.space);
        authorize_change(
            &destination_context,
            state::class(root.kind)?,
            Change::Update,
            &target.scope,
            now,
        )
        .map_err(|_| MutationError::Forbidden)?;
        let mut after = before.destination(root.kind, &target)?;
        if root.kind == RecordKind::Objects {
            after.identifier = Some(state::identifier(c, root, &after).await?);
        }
        let mut changes = vec![RowChange {
            head: root.clone(),
            before,
            after,
        }];
        let mut descendants = state::descendants(c, root).await?;
        let identities: BTreeSet<_> = descendants.iter().cloned().collect();
        let heads = locking::records(c, context, now, &identities, &identities).await?;
        if state::descendants(c, root).await? != descendants {
            return Err(MutationError::Changed);
        }
        let mut references = BTreeSet::new();
        for head in &heads {
            references.extend(
                query::dependencies(c, head)
                    .await
                    .map_err(|_| MutationError::Unavailable)?,
            );
        }
        locking::records(c, context, now, &references, &BTreeSet::new()).await?;
        for head in heads {
            check_lifecycle(c, &head).await?;
            authorize_change(
                context,
                state::class(head.kind)?,
                Change::Update,
                &head.scope,
                now,
            )
            .map_err(|_| MutationError::Forbidden)?;
            let before = Placement::load(c, &head).await?;
            let mut after = before.clone();
            if head.kind == RecordKind::Datasets {
                if root.kind == RecordKind::Objects {
                    after.collection = target.collection;
                }
                after.space = target.space;
                after.project = target.project;
                if target.space.is_none() {
                    return Err(MutationError::Invalid);
                }
            } else if head.kind == RecordKind::Objects {
                after.space = target.space;
                after.project = target.project;
                after.identifier = Some(state::identifier(c, &head, &after).await?);
            } else if head.kind == RecordKind::Collections {
                after.space = target.space;
            }
            changes.push(RowChange {
                head,
                before,
                after,
            });
        }
        descendants.clear();
        let mut touched_keys = BTreeSet::new();
        let mut guards = BTreeSet::new();
        for change in &changes {
            change.collect_parents(&mut touched_keys, &mut guards);
            if change.head.kind == RecordKind::Datasets {
                rules.check_dataset(
                    change
                        .head
                        .type_code
                        .as_deref()
                        .ok_or(MutationError::Unsupported)?,
                    change.after.object.is_some(),
                    target.space.is_some(),
                    change.after.collection.is_some(),
                )?;
            }
        }
        let mut touched = Vec::new();
        for (kind, key) in touched_keys {
            if changes
                .iter()
                .any(|change| change.head.kind == kind && change.head.technical_id == key)
            {
                continue;
            }
            let column = if kind == RecordKind::Spaces {
                "code"
            } else {
                "perm_id"
            };
            let id: String = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
                "SELECT {column} FROM {} WHERE id=$1",
                locking::table(kind)
            )))
            .bind(key)
            .fetch_one(&mut *c)
            .await
            .map_err(database_error)?;
            touched.push(locking::visible(c, context, now, kind, &id).await?);
        }
        locking::changed_parents(
            c,
            &touched
                .iter()
                .map(|h| (h.kind, h.technical_id, h.id.clone()))
                .collect::<Vec<_>>(),
        )
        .await?;
        let plan = Self {
            root: root.clone(),
            target,
            changes,
            touched,
            guards: guards.into_iter().collect(),
            observed: Vec::new(),
            rules: rules.clone(),
        };
        plan.check_guards(c).await?;
        for change in &plan.changes {
            if Placement::load(c, &change.head).await? != change.before {
                return Err(MutationError::Changed);
            }
            if change.head.kind == RecordKind::Objects {
                locking::advisory(c, "openmis:native-object-codes").await?;
            }
            state::check_duplicate(c, change).await?;
        }
        Ok(plan)
    }
    pub fn publication_scopes(&self) -> Vec<String> {
        let mut scopes: Vec<_> = self
            .changes
            .iter()
            .map(|r| &r.head)
            .chain(self.touched.iter())
            .flat_map(|h| [query_resource(h.kind), record_resource(h.kind, &h.id)])
            .collect();
        if self.root.kind == RecordKind::Projects {
            scopes.push(crate::openbis_7_0::records::ACCESS_RESOURCE.into());
        }
        scopes
    }
    pub async fn apply_in(
        &mut self,
        c: &mut PgConnection,
        actor: i64,
    ) -> Result<bool, MutationError> {
        self.check_guards(c).await?;
        for change in &self.changes {
            if Placement::load(c, &change.head).await? != change.before {
                return Err(MutationError::Changed);
            }
        }
        for change in &self.changes {
            change
                .apply(
                    c,
                    actor,
                    change.head != self.root,
                    self.root.kind != RecordKind::Projects,
                )
                .await?;
        }
        for head in &self.touched {
            sqlx::query(sqlx::AssertSqlSafe(format!("UPDATE {} SET modification_timestamp=current_timestamp,pers_id_modifier=$2 WHERE id=$1", locking::table(head.kind)))).bind(head.technical_id).bind(actor).execute(&mut *c).await.map_err(database_error)?;
        }
        Ok(self.changes[0].changed())
    }
    pub async fn capture_in(&mut self, c: &mut PgConnection) -> Result<(), MutationError> {
        self.observed.clear();
        for old in self
            .changes
            .iter()
            .map(|r| &r.head)
            .chain(self.touched.iter())
        {
            let head = query::head(c, old.kind, &old.id)
                .await
                .map_err(|_| MutationError::Unavailable)?
                .ok_or(MutationError::Changed)?;
            let revision = read(c, &head).await?.revision().into();
            self.observed.push((head, revision));
        }
        Ok(())
    }
    pub async fn recheck_in(
        &self,
        c: &mut PgConnection,
        context: &AccessContext,
        now: i64,
        access: &AccessDirectory,
        actor: &str,
    ) -> Result<(), MutationError> {
        if self.observed.len() != self.changes.len() + self.touched.len() {
            return Err(MutationError::Changed);
        }
        self.check_guards(c).await?;
        let original_context = project_scope(
            context,
            &self.root,
            self.root
                .scope
                .space_id
                .as_ref()
                .and_then(|id| id.parse().ok()),
        );
        for (head, revision) in &self.observed {
            let current = locking::visible(c, context, now, head.kind, &head.id).await?;
            if current != *head || read(c, &current).await?.revision() != revision {
                return Err(MutationError::Changed);
            }
        }
        for change in &self.changes {
            authorize_change(
                &original_context,
                state::class(change.head.kind)?,
                Change::Update,
                &change.head.scope,
                now,
            )
            .map_err(|_| MutationError::Forbidden)?;
            if Placement::load(c, &change.head).await? != change.after {
                return Err(MutationError::Changed);
            }
            let head = locking::visible(c, context, now, change.head.kind, &change.head.id).await?;
            authorize_change(
                context,
                state::class(head.kind)?,
                Change::Update,
                &head.scope,
                now,
            )
            .map_err(|_| MutationError::Forbidden)?;
            check_lifecycle(c, &head).await?;
            if head.kind == RecordKind::Projects {
                continue;
            }
            if head.kind == RecordKind::Datasets {
                self.rules.check_dataset(
                    head.type_code
                        .as_deref()
                        .ok_or(MutationError::Unsupported)?,
                    change.after.object.is_some(),
                    head.scope.space_id.is_some(),
                    change.after.collection.is_some(),
                )?;
            }
            let record = read(c, &head).await?;
            let values = record_properties(&record)?;
            behaviors::validate_in(
                c,
                access,
                ValidationRequest {
                    supplied: Some(&Default::default()),
                    actor,
                    now,
                    kind: state::entity_kind(head.kind)?,
                    type_code: head
                        .type_code
                        .as_deref()
                        .ok_or(MutationError::Unsupported)?,
                    values,
                    previous: Some((head.technical_id, values)),
                },
            )
            .await?;
        }
        Ok(())
    }
    async fn check_guards(&self, c: &mut PgConnection) -> Result<(), MutationError> {
        self.target.recheck(c).await?;
        for (kind, key, column) in &self.guards {
            let deleted = if *kind == RecordKind::Collections || *kind == RecordKind::Objects {
                "del_id IS NOT NULL"
            } else {
                "false"
            };
            let (frozen, deleted): (bool, bool) = sqlx::query_as(sqlx::AssertSqlSafe(format!(
                "SELECT {column},{deleted} FROM {} WHERE id=$1",
                locking::table(*kind)
            )))
            .bind(key)
            .fetch_one(&mut *c)
            .await
            .map_err(database_error)?;
            if deleted {
                return Err(MutationError::NotFound);
            }
            if frozen {
                return Err(MutationError::Protected);
            }
        }
        Ok(())
    }
}

/// Project grants follow the immutable project key when this transaction changes
/// its space. Reconstruct the previous scope only for checking the locked source;
/// destination authorization still uses the fresh native context.
fn project_scope(context: &AccessContext, root: &query::Head, space: Option<i64>) -> AccessContext {
    let mut context = context.clone();
    if root.kind == RecordKind::Projects
        && let Some(space) = space
    {
        for grant in &mut context.grants {
            if let openmis_domain::authorization::Scope::Project {
                space_id,
                project_id,
            } = &mut grant.scope
                && *project_id == root.technical_id.to_string()
            {
                *space_id = space.to_string();
            }
        }
    }
    context
}
