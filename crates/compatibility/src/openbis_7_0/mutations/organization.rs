//! Verified space/project writes. No transaction is committed here: the trusted
//! coordinator persists the plan, applies it, rechecks it, and prepares it.
mod apply;
use super::{
    MutationError, NativeMutationRules, database_error,
    identifiers::{NativeSequence, SequencePreview, format_perm_id, preview_sequence_in},
    locking,
    research::movement::{Movement, Plan as MovementPlan},
    transaction::{self, TransactionSeal},
};
use crate::openbis_7_0::{
    access::AccessDirectory,
    records::{
        ACCESS_RESOURCE, CanonicalRecord, ReadBarrier, RecordKind, RecordReader, query,
        query_resource, record_resource,
    },
};
use openmis_domain::{
    authorization::{AccessContext, Action, Resource, authorize, instance_administrator},
    entities::mutations::{Change, RecordClass, authorize_change, normalize_code},
};
use sqlx::{PgConnection, Row};

#[derive(Debug, Clone)]
pub enum OrganizationCommand {
    CreateSpace {
        code: String,
        description: Option<String>,
    },
    CreateProject {
        code: String,
        space: String,
        description: Option<String>,
    },
    UpdateSpace {
        id: String,
        description: Option<String>,
        expected_revision: String,
    },
    UpdateProject {
        id: String,
        /// None leaves the description unchanged; Some(None) clears it.
        description: Option<Option<String>>,
        space: Option<String>,
        expected_revision: String,
    },
}
impl OrganizationCommand {
    fn kind(&self) -> RecordClass {
        match self {
            Self::CreateSpace { .. } | Self::UpdateSpace { .. } => RecordClass::Space,
            _ => RecordClass::Project,
        }
    }
    fn change(&self) -> Change {
        match self {
            Self::CreateSpace { .. } | Self::CreateProject { .. } => Change::Create,
            _ => Change::Update,
        }
    }
    fn description(&self) -> Option<&Option<String>> {
        match self {
            Self::CreateSpace { description, .. }
            | Self::CreateProject { description, .. }
            | Self::UpdateSpace { description, .. } => Some(description),
            Self::UpdateProject { description, .. } => description.as_ref(),
        }
    }
}

pub struct OrganizationWriter<B> {
    access: AccessDirectory,
    reader: RecordReader<B>,
    rules: NativeMutationRules,
}
impl<B: ReadBarrier> OrganizationWriter<B> {
    pub fn new(access: AccessDirectory, reader: RecordReader<B>) -> Self {
        Self {
            access,
            reader,
            rules: NativeMutationRules::default(),
        }
    }
    pub fn with_native_rules(mut self, rules: NativeMutationRules) -> Self {
        self.rules = rules;
        self
    }
    pub async fn validate_in(
        &self,
        connection: &mut PgConnection,
        actor: &str,
        command: OrganizationCommand,
    ) -> Result<PlannedOrganization, MutationError> {
        let actor_key = actor
            .parse::<i64>()
            .ok()
            .filter(|v| *v > 0)
            .ok_or(MutationError::Invalid)?;
        transaction::lock_access(
            connection,
            matches!(
                command,
                OrganizationCommand::CreateSpace { .. }
                    | OrganizationCommand::UpdateProject { space: Some(_), .. }
            ),
        )
        .await?;
        if matches!(
            command,
            OrganizationCommand::UpdateProject {
                description: None,
                space: None,
                ..
            }
        ) {
            return Err(MutationError::Invalid);
        }
        let (context, now) = transaction::context(connection, &self.access, actor).await?;
        // Check visibility without a row lock first. An inaccessible record must
        // not disclose its existence by returning a contention error.
        self.target(connection, &context, now, &command, false)
            .await?;
        let target = self
            .target(connection, &context, now, &command, true)
            .await?;
        if command
            .description()
            .and_then(|d| d.as_ref())
            .is_some_and(|s| s.chars().count() > 2000 || s.contains('\0'))
        {
            return Err(MutationError::Invalid);
        }
        let mut sequences = Vec::new();
        let mut grant_id = None;
        let mut allocated_ids = Vec::new();
        let (id, technical_id) = if command.change() == Change::Create {
            let code = target.code.as_ref().ok_or(MutationError::Invalid)?;
            let id = if command.kind() == RecordClass::Project {
                let preview = preview_sequence_in(connection, NativeSequence::PermId, 1).await?;
                let millis: i64 = sqlx::query_scalar(
                    "SELECT floor(extract(epoch FROM current_timestamp)*1000)::bigint",
                )
                .fetch_one(&mut *connection)
                .await
                .map_err(database_error)?;
                let id = format_perm_id(millis, preview.values()[0])?;
                sequences.push(preview);
                id
            } else {
                code.clone()
            };
            let sequence = if command.kind() == RecordClass::Space {
                NativeSequence::Space
            } else {
                NativeSequence::Project
            };
            let preview = preview_sequence_in(connection, sequence, 1).await?;
            let key = preview.values()[0];
            sequences.push(preview);
            allocated_ids.push(format!("{}:{key}", sequence.name()));
            if command.kind() == RecordClass::Space && !instance_administrator(&context, now) {
                let preview =
                    preview_sequence_in(connection, NativeSequence::RoleAssignment, 1).await?;
                grant_id = Some(preview.values()[0]);
                allocated_ids.push(format!(
                    "{}:{}",
                    NativeSequence::RoleAssignment.name(),
                    preview.values()[0]
                ));
                sequences.push(preview);
            }
            allocated_ids.push(id.clone());
            (id, key)
        } else {
            let (id, expected) = match &command {
                OrganizationCommand::UpdateSpace {
                    id,
                    expected_revision,
                    ..
                }
                | OrganizationCommand::UpdateProject {
                    id,
                    expected_revision,
                    ..
                } => (id, expected_revision),
                _ => unreachable!(),
            };
            if expected.is_empty() || expected.len() > 256 {
                return Err(MutationError::Precondition);
            }
            // Read the full canonical state in the same transaction that holds
            // native row/access locks through the coordinator decision.
            let canonical = self
                .reader
                .transaction_record(connection, actor, record_kind(command.kind()), id)
                .await
                .map_err(|e| match e {
                    crate::openbis_7_0::records::ReadError::NotFound => MutationError::NotFound,
                    _ => MutationError::Unavailable,
                })?;
            if canonical.revision() != expected {
                return Err(MutationError::Precondition);
            }
            let frozen = match &canonical {
                CanonicalRecord::Space(record) => record.entity.frozen,
                CanonicalRecord::Project(record) => record.entity.frozen,
                _ => return Err(MutationError::Invalid),
            };
            if frozen {
                return Err(MutationError::Protected);
            }
            (id.clone(), target.key.ok_or(MutationError::NotFound)?)
        };
        let kind = record_kind(command.kind());
        let mut scopes = vec![query_resource(kind), record_resource(kind, &id)];
        let movement = if let OrganizationCommand::UpdateProject {
            space: Some(space), ..
        } = &command
        {
            locking::definitions(connection).await?;
            let head = locking::visible(connection, &context, now, kind, &id).await?;
            let plan = MovementPlan::prepare_in(
                connection,
                &context,
                now,
                &head,
                &Movement::Project {
                    space: space.clone(),
                },
                &self.rules,
            )
            .await?;
            scopes.extend(plan.publication_scopes());
            Some(plan)
        } else {
            None
        };
        if grant_id.is_some() {
            scopes.push(ACCESS_RESOURCE.into());
        }
        scopes.sort();
        scopes.dedup();
        let seal = TransactionSeal::capture(connection).await?;
        Ok(PlannedOrganization {
            command,
            actor: actor.into(),
            actor_key,
            id,
            technical_id,
            target,
            grant_id,
            sequences: Some(sequences),
            seal,
            allocated_ids,
            scopes,
            applied: false,
            applied_revision: None,
            movement,
        })
    }

    async fn target(
        &self,
        connection: &mut PgConnection,
        context: &AccessContext,
        now: i64,
        command: &OrganizationCommand,
        locked: bool,
    ) -> Result<Target, MutationError> {
        let target = match command {
            OrganizationCommand::CreateSpace { code, .. } => {
                let scope = Resource {
                    space_id: None,
                    project_id: None,
                    is_internal: false,
                };
                authorize_change(context, RecordClass::Space, Change::Create, &scope, now)
                    .map_err(|_| MutationError::Forbidden)?;
                let code = normalize_code(code).map_err(|_| MutationError::Invalid)?;
                let exists: bool =
                    sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM spaces WHERE code=$1)")
                        .bind(&code)
                        .fetch_one(connection)
                        .await
                        .map_err(database_error)?;
                if exists {
                    return Err(MutationError::Conflict);
                }
                Target {
                    key: None,
                    parent: None,
                    scope,
                    code: Some(code),
                }
            }
            OrganizationCommand::CreateProject { code, space, .. } => {
                let query = if locked {
                    "SELECT id,frozen,frozen_for_proj FROM spaces WHERE code=$1 FOR UPDATE NOWAIT"
                } else {
                    "SELECT id,frozen,frozen_for_proj FROM spaces WHERE code=$1"
                };
                let row = sqlx::query(query)
                    .bind(space)
                    .fetch_optional(&mut *connection)
                    .await
                    .map_err(database_error)?
                    .ok_or(MutationError::NotFound)?;
                let parent: i64 = row.get("id");
                let scope = Resource {
                    space_id: Some(parent.to_string()),
                    project_id: None,
                    is_internal: false,
                };
                visible(context, &scope, now)?;
                authorize_change(context, RecordClass::Project, Change::Create, &scope, now)
                    .map_err(|_| MutationError::Forbidden)?;
                if row.get::<bool, _>("frozen_for_proj") {
                    return Err(MutationError::Protected);
                }
                let code = normalize_code(code).map_err(|_| MutationError::Invalid)?;
                let exists: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM projects WHERE space_id=$1 AND code=$2)",
                )
                .bind(parent)
                .bind(&code)
                .fetch_one(connection)
                .await
                .map_err(database_error)?;
                if exists {
                    return Err(MutationError::Conflict);
                }
                Target {
                    key: None,
                    parent: Some(parent),
                    scope,
                    code: Some(code),
                }
            }
            OrganizationCommand::UpdateSpace { id, .. } => {
                let query = if locked {
                    "SELECT id,frozen FROM spaces WHERE code=$1 FOR UPDATE NOWAIT"
                } else {
                    "SELECT id,frozen FROM spaces WHERE code=$1"
                };
                let row = sqlx::query(query)
                    .bind(id)
                    .fetch_optional(connection)
                    .await
                    .map_err(database_error)?
                    .ok_or(MutationError::NotFound)?;
                let key: i64 = row.get("id");
                let scope = Resource {
                    space_id: Some(key.to_string()),
                    project_id: None,
                    is_internal: false,
                };
                visible(context, &scope, now)?;
                authorize_change(context, RecordClass::Space, Change::Update, &scope, now)
                    .map_err(|_| MutationError::Forbidden)?;
                Target {
                    key: Some(key),
                    parent: None,
                    scope,
                    code: None,
                }
            }
            OrganizationCommand::UpdateProject { id, .. } => {
                let query = if locked {
                    "SELECT p.id,p.space_id,p.frozen FROM projects p JOIN spaces s ON s.id=p.space_id WHERE p.perm_id=$1 FOR UPDATE OF p,s NOWAIT"
                } else {
                    "SELECT p.id,p.space_id,p.frozen FROM projects p JOIN spaces s ON s.id=p.space_id WHERE p.perm_id=$1"
                };
                let row = sqlx::query(query)
                    .bind(id)
                    .fetch_optional(connection)
                    .await
                    .map_err(database_error)?
                    .ok_or(MutationError::NotFound)?;
                let key: i64 = row.get("id");
                let parent: i64 = row.get("space_id");
                let scope = Resource {
                    space_id: Some(parent.to_string()),
                    project_id: Some(key.to_string()),
                    is_internal: false,
                };
                visible(context, &scope, now)?;
                authorize_change(context, RecordClass::Project, Change::Update, &scope, now)
                    .map_err(|_| MutationError::Forbidden)?;
                Target {
                    key: Some(key),
                    parent: Some(parent),
                    scope,
                    code: None,
                }
            }
        };
        Ok(target)
    }
}
fn visible(context: &AccessContext, scope: &Resource, now: i64) -> Result<(), MutationError> {
    authorize(context, Action::Read, scope, now).map_err(|_| MutationError::NotFound)
}
fn record_kind(kind: RecordClass) -> RecordKind {
    match kind {
        RecordClass::Space => RecordKind::Spaces,
        _ => RecordKind::Projects,
    }
}
struct Target {
    key: Option<i64>,
    parent: Option<i64>,
    scope: Resource,
    code: Option<String>,
}
pub struct PlannedOrganization {
    command: OrganizationCommand,
    actor: String,
    actor_key: i64,
    id: String,
    technical_id: i64,
    target: Target,
    grant_id: Option<i64>,
    sequences: Option<Vec<SequencePreview>>,
    seal: TransactionSeal,
    allocated_ids: Vec<String>,
    scopes: Vec<String>,
    applied: bool,
    applied_revision: Option<String>,
    movement: Option<MovementPlan>,
}
impl PlannedOrganization {
    pub fn receipt_scope(&self) -> &Resource {
        &self.target.scope
    }
    pub fn id(&self) -> &str {
        &self.id
    }
    pub fn kind(&self) -> RecordKind {
        record_kind(self.command.kind())
    }
    pub fn allocated_ids(&self) -> &[String] {
        &self.allocated_ids
    }
    pub fn publication_scopes(&self) -> &[String] {
        &self.scopes
    }
}
