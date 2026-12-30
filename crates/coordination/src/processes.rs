//! Durable workflow snapshots, written in the same transaction as their receipt.
use crate::{control::ControlStore, management::ManagementError};
use openmis_domain::{
    catalog::CatalogRelease,
    metadata::bundle::ModelBundle,
    process::{
        self, CatalogResolver, CatalogSelection, ProcessDefinition, ProcessDraft, ProcessState,
        Workspace,
    },
};
use serde_json::Value;
use sqlx::{PgConnection, Row};
use std::collections::BTreeMap;

pub enum ProcessCommand {
    Create {
        draft: ProcessDraft,
        actor: String,
        authorization_revision: String,
    },
    Update {
        id: String,
        expected_revision: String,
        draft: ProcessDraft,
        actor: String,
        authorization_revision: String,
    },
    Publish {
        id: String,
        expected_revision: String,
        actor: String,
        authorization_revision: String,
    },
}
const READ_SCOPES: &[&str] = &[
    "native:access",
    "records:spaces",
    "records:projects",
    "processes",
];
impl ProcessCommand {
    fn authorization_revision(&self) -> &str {
        match self {
            Self::Create {
                authorization_revision,
                ..
            }
            | Self::Update {
                authorization_revision,
                ..
            }
            | Self::Publish {
                authorization_revision,
                ..
            } => authorization_revision,
        }
    }

    pub(crate) fn operation(&self) -> &'static str {
        match self {
            Self::Create { .. } => "create_process",
            Self::Update { .. } => "update_process",
            Self::Publish { .. } => "publish_process",
        }
    }
    pub(crate) fn actor(&self) -> &str {
        match self {
            Self::Create { actor, .. }
            | Self::Update { actor, .. }
            | Self::Publish { actor, .. } => actor,
        }
    }
}
struct Catalog(BTreeMap<String, (CatalogRelease, ModelBundle)>);
impl CatalogResolver for Catalog {
    fn approved_release(&self, id: &str) -> Option<CatalogSelection<'_>> {
        self.0
            .get(id)
            .map(|(release, bundle)| CatalogSelection { release, bundle })
    }
}
async fn catalog(
    connection: &mut PgConnection,
    draft: &ProcessDraft,
) -> Result<Catalog, ManagementError> {
    draft
        .validate_graph()
        .map_err(|_| ManagementError::Invalid)?;
    let mut entries = BTreeMap::new();
    let mut bytes = 0;
    for id in &draft.schema_release_ids {
        let (metadata,document):(Value,String)=sqlx::query_as("SELECT metadata,document FROM openmis_control.catalog_release WHERE installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) AND id=$1")
            .bind(id).fetch_optional(&mut *connection).await.map_err(unavailable)?.ok_or(ManagementError::NotFound)?;
        bytes += document.len();
        if bytes > 512 * 1024 * 1024 {
            return Err(ManagementError::Capacity);
        }
        entries.insert(
            id.clone(),
            (
                serde_json::from_value(metadata).map_err(|_| ManagementError::Unavailable)?,
                serde_json::from_str(&document).map_err(|_| ManagementError::Unavailable)?,
            ),
        );
    }
    Ok(Catalog(entries))
}
fn unavailable(_: sqlx::Error) -> ManagementError {
    ManagementError::Unavailable
}
fn revision(id: &str, number: i64) -> String {
    format!("process:{id}:{number}")
}
pub(crate) fn revision_number(id: &str, value: &str) -> Result<i64, ManagementError> {
    let number = value
        .strip_prefix(&format!("process:{id}:"))
        .ok_or(ManagementError::Invalid)?
        .parse::<i64>()
        .map_err(|_| ManagementError::Invalid)?;
    if number <= 0 || revision(id, number) != value {
        return Err(ManagementError::Invalid);
    }
    Ok(number)
}
pub(crate) async fn apply_in(
    connection: &mut PgConnection,
    command: ProcessCommand,
) -> Result<ProcessDefinition, ManagementError> {
    if command.actor().is_empty() || command.actor().len() > 512 {
        return Err(ManagementError::Invalid);
    }
    // execute_management holds the installation lock, which also serializes
    // native admission/publication and handover. Reject permission or placement
    // changes since the service's fresh workspace checks before persisting anything.
    if crate::management::reads::management_read_revision_in(connection, READ_SCOPES).await?
        != command.authorization_revision()
    {
        return Err(ManagementError::Unavailable);
    }
    let actor = command.actor().to_owned();
    let (id, number, draft, published_revision, state) = match command {
        ProcessCommand::Create { draft, .. } => {
            let id: String = sqlx::query_scalar("SELECT gen_random_uuid()::text")
                .fetch_one(&mut *connection)
                .await
                .map_err(unavailable)?;
            (id, 1, draft, None, ProcessState::Draft)
        }
        ProcessCommand::Update {
            id,
            expected_revision,
            draft,
            ..
        } => {
            let old = locked_head(connection, &id, &expected_revision).await?;
            let number = revision_number(&id, &old.revision)?
                .checked_add(1)
                .ok_or(ManagementError::Capacity)?;
            (
                id,
                number,
                draft,
                old.published_revision,
                ProcessState::Draft,
            )
        }
        ProcessCommand::Publish {
            id,
            expected_revision,
            ..
        } => {
            let old = locked_head(connection, &id, &expected_revision).await?;
            if old.state != ProcessState::Draft {
                return Err(ManagementError::Conflict);
            }
            let number = revision_number(&id, &old.revision)?
                .checked_add(1)
                .ok_or(ManagementError::Capacity)?;
            let published = revision(&id, number);
            (
                id,
                number,
                old.draft,
                Some(published),
                ProcessState::Published,
            )
        }
    };
    let selected = catalog(connection, &draft).await?;
    // Draft proposals are resolved by the authorized service preview port. They
    // are inactive context; only publication must resolve exclusively approved
    // storage at this transaction boundary.
    if state == ProcessState::Published || draft.proposal_ids.is_empty() {
        process::compose(&draft, &selected, state == ProcessState::Published)
            .map_err(|_| ManagementError::Conflict)?;
    }
    let updated: i64 =
        sqlx::query_scalar("SELECT (extract(epoch FROM clock_timestamp())*1000000)::bigint")
            .fetch_one(&mut *connection)
            .await
            .map_err(unavailable)?;
    let record = ProcessDefinition {
        revision: revision(&id, number),
        id,
        draft,
        state,
        published_revision,
        author_id: actor,
        updated_at_unix_micros: updated,
    };
    if number == 1 {
        sqlx::query("INSERT INTO openmis_control.process(installation_id,id,head,workspace_kind,workspace_id) SELECT id,$1,$2,$3,$4 FROM openmis_control.installation WHERE singleton")
            .bind(&record.id).bind(number).bind(&record.draft.workspace.kind).bind(&record.draft.workspace.id).execute(&mut *connection).await.map_err(unavailable)?;
    } else {
        sqlx::query("UPDATE openmis_control.process SET head=$2,workspace_kind=$3,workspace_id=$4 WHERE installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) AND id=$1")
            .bind(&record.id).bind(number).bind(&record.draft.workspace.kind).bind(&record.draft.workspace.id).execute(&mut *connection).await.map_err(unavailable)?;
    }
    let document = serde_json::to_value(&record).map_err(|_| ManagementError::Invalid)?;
    sqlx::query("INSERT INTO openmis_control.process_revision(installation_id,process_id,number,document) SELECT id,$1,$2,$3 FROM openmis_control.installation WHERE singleton")
        .bind(&record.id).bind(number).bind(document).execute(&mut *connection).await.map_err(unavailable)?;
    sqlx::query("INSERT INTO openmis_control.publication_version(resource,version) VALUES('processes',1) ON CONFLICT(resource) DO UPDATE SET version=openmis_control.publication_version.version+1")
        .execute(&mut *connection).await.map_err(unavailable)?;
    Ok(record)
}
async fn locked_head(
    connection: &mut PgConnection,
    id: &str,
    expected: &str,
) -> Result<ProcessDefinition, ManagementError> {
    let row=sqlx::query("SELECT r.document FROM openmis_control.process p JOIN openmis_control.process_revision r ON (r.installation_id,r.process_id,r.number)=(p.installation_id,p.id,p.head) WHERE p.installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) AND p.id=$1 FOR UPDATE OF p")
        .bind(id).fetch_optional(connection).await.map_err(unavailable)?.ok_or(ManagementError::NotFound)?;
    let value: ProcessDefinition =
        serde_json::from_value(row.get("document")).map_err(|_| ManagementError::Unavailable)?;
    if value.revision != expected {
        return Err(ManagementError::Precondition);
    }
    Ok(value)
}
/// Small authorization candidates; never load hidden workflow documents to list a page.
pub struct ProcessHead {
    pub id: String,
    pub revision: String,
    pub workspace: Workspace,
}
impl ControlStore {
    pub async fn process_read_revision(&self) -> Result<String, ManagementError> {
        self.management_read_revision(READ_SCOPES).await
    }
    pub async fn process_heads(
        &self,
        after: Option<&str>,
        exact: Option<&str>,
        limit: u16,
    ) -> Result<Vec<ProcessHead>, ManagementError> {
        if !(1..=64).contains(&limit)
            || [after, exact]
                .into_iter()
                .flatten()
                .any(|id| id.is_empty() || id.len() > 512 || id.contains('\0'))
        {
            return Err(ManagementError::Invalid);
        }
        let rows=sqlx::query("SELECT id,head,workspace_kind,workspace_id FROM openmis_control.process WHERE installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) AND ($1::text IS NULL OR id>$1) AND ($2::text IS NULL OR id=$2) ORDER BY id LIMIT $3")
            .bind(after).bind(exact).bind(i64::from(limit)).fetch_all(&self.pool).await.map_err(unavailable)?;
        Ok(rows
            .into_iter()
            .map(|r| {
                let id: String = r.get("id");
                ProcessHead {
                    revision: revision(&id, r.get("head")),
                    id,
                    workspace: Workspace {
                        kind: r.get("workspace_kind"),
                        id: r.get("workspace_id"),
                    },
                }
            })
            .collect())
    }
    pub async fn process_revision_workspace(
        &self,
        id: &str,
        rev: &str,
    ) -> Result<Workspace, ManagementError> {
        let number = revision_number(id, rev)?;
        let value:Value=sqlx::query_scalar("SELECT document->'draft'->'workspace' FROM openmis_control.process_revision WHERE installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) AND process_id=$1 AND number=$2")
            .bind(id).bind(number).fetch_optional(&self.pool).await.map_err(unavailable)?.ok_or(ManagementError::NotFound)?;
        serde_json::from_value(value).map_err(|_| ManagementError::Unavailable)
    }

    /// Authorization belongs to the service; historic and current workspace
    /// visibility must both pass before exposing an old revision.
    pub async fn process_definition(
        &self,
        id: &str,
        revision: Option<&str>,
    ) -> Result<ProcessDefinition, ManagementError> {
        if id.is_empty() || id.len() > 512 {
            return Err(ManagementError::Invalid);
        }
        let number = revision.map(|r| revision_number(id, r)).transpose()?;
        let value:Value=sqlx::query_scalar("SELECT r.document FROM openmis_control.process p JOIN openmis_control.process_revision r ON r.installation_id=p.installation_id AND r.process_id=p.id AND r.number=coalesce($2,p.head) WHERE p.installation_id=(SELECT id FROM openmis_control.installation WHERE singleton) AND p.id=$1")
            .bind(id).bind(number).fetch_optional(&self.pool).await.map_err(unavailable)?.ok_or(ManagementError::NotFound)?;
        serde_json::from_value(value).map_err(|_| ManagementError::Unavailable)
    }
}
