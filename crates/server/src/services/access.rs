//! Read-only HTTP-side access services. Mutations enter the durable job queue;
//! this module never obtains a native write transaction.
mod visibility;
use super::{
    access_mutations,
    records::{PageRequest, page_info},
};
use crate::auth::{providers::IdentityBinding, settings::AuthConfig};
use openmis_compatibility::openbis_7_0::{
    access::AccessDirectory,
    access_mutations::AccessKind,
    access_records::{AccessBrowse, AccessCursor, AccessQuery, AccessReadError, AccessReader},
    mutations::MutationError,
    records::{ACCESS_RESOURCE, ReadBarrier, ReadSettings},
};
use openmis_contracts::{Wire, dto};
use openmis_coordination::{
    control::ControlStore,
    jobs::{JobError, JobQueue, Submission},
    operation::OperationRequest,
    publication::Publication,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgPool;

pub struct AccessServices {
    access: AccessDirectory,
    publication: Publication,
    control: ControlStore,
    reader: AccessReader<Publication>,
    bindings: Vec<IdentityBinding>,
}
pub struct AccessResponse {
    pub value: Value,
    pub revision: String,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessFailure {
    Invalid,
    NotFound,
    Forbidden,
    Unavailable,
    Capacity,
    StaleCursor,
    Precondition,
    Conflict,
}
impl From<AccessReadError> for AccessFailure {
    fn from(v: AccessReadError) -> Self {
        match v {
            AccessReadError::Invalid => Self::Invalid,
            AccessReadError::NotFound => Self::NotFound,
            AccessReadError::Forbidden => Self::Forbidden,
            AccessReadError::Unavailable => Self::Unavailable,
            AccessReadError::Capacity => Self::Capacity,
            AccessReadError::StaleCursor => Self::StaleCursor,
        }
    }
}
impl From<MutationError> for AccessFailure {
    fn from(v: MutationError) -> Self {
        match v {
            MutationError::Invalid | MutationError::Unsupported => Self::Invalid,
            MutationError::NotFound => Self::NotFound,
            MutationError::Forbidden | MutationError::Protected => Self::Forbidden,
            MutationError::Precondition | MutationError::Changed => Self::Precondition,
            MutationError::Conflict => Self::Conflict,
            _ => Self::Unavailable,
        }
    }
}
impl From<JobError> for AccessFailure {
    fn from(v: JobError) -> Self {
        match v {
            JobError::Invalid => Self::Invalid,
            JobError::Conflict => Self::Conflict,
            JobError::Capacity => Self::Capacity,
            _ => Self::Unavailable,
        }
    }
}

impl AccessServices {
    pub fn new(
        pool: PgPool,
        access: AccessDirectory,
        publication: Publication,
        control: ControlStore,
        settings: ReadSettings,
        authentication: &AuthConfig,
    ) -> Result<Self, AccessFailure> {
        Ok(Self {
            reader: AccessReader::new(pool, access.clone(), publication.clone(), settings)?,
            access,
            publication,
            control,
            bindings: authentication.bindings.clone(),
        })
    }
    pub async fn detail(
        &self,
        actor: &str,
        now: i64,
        kind: AccessKind,
        id: &str,
    ) -> Result<AccessResponse, AccessFailure> {
        let record = self.reader.detail(actor, now, kind, id).await?;
        let value = access_mutations::value(&record, &self.bindings);
        validate(kind, false, &value)?;
        Ok(AccessResponse {
            value,
            revision: record.revision,
        })
    }
    pub async fn list(
        &self,
        actor: &str,
        now: i64,
        query: AccessQuery,
        page: PageRequest,
    ) -> Result<AccessResponse, AccessFailure> {
        let binding = json!({"route":"access","query":query,"limit":page.limit});
        let after = self
            .restore::<AccessCursor>(actor, &binding, page.cursor.as_deref())
            .await?;
        let kind = query.kind;
        let result = self
            .reader
            .list(
                actor,
                now,
                query,
                AccessBrowse {
                    limit: page.limit,
                    after,
                },
            )
            .await?;
        let items: Vec<_> = result
            .items
            .iter()
            .map(|r| access_mutations::value(r, &self.bindings))
            .collect();
        let next = self.save(actor, &binding, result.next).await?;
        let value = json!({"items":items,"page":page_info(next)});
        validate(kind, true, &value)?;
        Ok(AccessResponse {
            value,
            revision: result.revision,
        })
    }
    async fn restore<T: serde::de::DeserializeOwned>(
        &self,
        actor: &str,
        query: &Value,
        token: Option<&str>,
    ) -> Result<Option<T>, AccessFailure> {
        let Some(token) = token else { return Ok(None) };
        let value = self
            .control
            .resolve_read_cursor(actor, query, token)
            .await
            .map_err(cursor_error)?;
        serde_json::from_value(value)
            .map(Some)
            .map_err(|_| AccessFailure::Invalid)
    }
    async fn save<T: Serialize>(
        &self,
        actor: &str,
        query: &Value,
        next: Option<T>,
    ) -> Result<Option<String>, AccessFailure> {
        let Some(next) = next else { return Ok(None) };
        let value = serde_json::to_value(next).map_err(|_| AccessFailure::Unavailable)?;
        self.control
            .save_read_cursor(actor, query, &value)
            .await
            .map(Some)
            .map_err(cursor_error)
    }
    pub async fn submit(
        &self,
        queue: &JobQueue,
        request: OperationRequest,
        now: i64,
    ) -> Result<String, AccessFailure> {
        let command = access_mutations::commands::decode(&request, &self.bindings)?;
        // Existing receipts still pass the operation endpoint's current
        // authorization check before a response can be returned.
        if let Some(existing) = queue.lookup_request(&request).await? {
            return Ok(submission_id(existing));
        }
        let scope = self.reader.admit(&request.principal, now, &command).await?;
        let targets = vec![visibility::scope_token(&scope)];
        Ok(submission_id(queue.submit_visible(request, targets).await?))
    }
    pub async fn roles(
        &self,
        actor: &str,
        now: i64,
        page: PageRequest,
    ) -> Result<AccessResponse, AccessFailure> {
        if !(1..=200).contains(&page.limit) {
            return Err(AccessFailure::Invalid);
        }
        let binding = json!({"route":"access-roles","limit":page.limit});
        let cursor = self
            .restore::<RoleCursor>(actor, &binding, page.cursor.as_deref())
            .await?;
        let permit = self
            .publication
            .enter(vec![ACCESS_RESOURCE.into()])
            .await
            .map_err(|_| AccessFailure::Unavailable)?;
        let revision = self.publication.cursor_revision(&permit).to_owned();
        let context = self
            .access
            .current(actor)
            .await
            .map_err(|_| AccessFailure::Unavailable)?
            .ok_or(AccessFailure::Forbidden)?;
        openmis_compatibility::openbis_7_0::access_records::authorize_directory(
            &context,
            now,
            AccessKind::Grant,
        )?;
        if cursor.as_ref().is_some_and(|c| c.revision != revision) {
            return Err(AccessFailure::StaleCursor);
        }
        let start = cursor.map_or(0, |c| c.after);
        let roles = roles();
        if start >= roles.len() {
            return Err(AccessFailure::Invalid);
        }
        let end = (start + page.limit as usize).min(roles.len());
        let next = self
            .save(
                actor,
                &binding,
                (end < roles.len()).then(|| RoleCursor {
                    after: end,
                    revision: revision.clone(),
                }),
            )
            .await?;
        let value = json!({"items":&roles[start..end],"page":page_info(next)});
        dto::RolePage::from_json(&value.to_string()).map_err(|_| AccessFailure::Unavailable)?;
        self.publication
            .finish(permit)
            .await
            .map_err(|_| AccessFailure::Unavailable)?;
        Ok(AccessResponse { value, revision })
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RoleCursor {
    after: usize,
    revision: String,
}
fn submission_id(s: Submission) -> String {
    match s {
        Submission::Job(j) => j.id,
        Submission::ExistingOperation(r) => r.id,
    }
}
fn cursor_error(e: openmis_coordination::operation::OperationError) -> AccessFailure {
    use openmis_coordination::operation::OperationError;
    match e {
        OperationError::Invalid => AccessFailure::Invalid,
        OperationError::Capacity => AccessFailure::Capacity,
        _ => AccessFailure::Unavailable,
    }
}
fn validate(kind: AccessKind, page: bool, value: &Value) -> Result<(), AccessFailure> {
    let text = value.to_string();
    let result = match (kind, page) {
        (AccessKind::Identity, false) => dto::Identity::from_json(&text).map(|_| ()),
        (AccessKind::Identity, true) => dto::IdentityPage::from_json(&text).map(|_| ()),
        (AccessKind::Group, false) => dto::Group::from_json(&text).map(|_| ()),
        (AccessKind::Group, true) => dto::GroupPage::from_json(&text).map(|_| ()),
        (AccessKind::Membership, false) => dto::Membership::from_json(&text).map(|_| ()),
        (AccessKind::Membership, true) => dto::MembershipPage::from_json(&text).map(|_| ()),
        (AccessKind::Grant, false) => dto::Grant::from_json(&text).map(|_| ()),
        (AccessKind::Grant, true) => dto::GrantPage::from_json(&text).map(|_| ()),
    };
    result.map_err(|_| AccessFailure::Unavailable)
}
fn roles() -> Vec<Value> {
    vec![
        json!({"code":"ADMIN","description":"Administration within the assigned scope; project grants do not permit freezing.","supported_scopes":["instance","space","project"],"actions":["read","write","delete","freeze","manage_permissions"]}),
        json!({"code":"ETL_SERVER","description":"Native ingestion and research changes within the assigned scope.","supported_scopes":["instance","space"],"actions":["read","write","delete"]}),
        json!({"code":"OBSERVER","description":"Read permitted resources within the assigned scope.","supported_scopes":["instance","space","project"],"actions":["read"]}),
        json!({"code":"POWER_USER","description":"Research editing and deletion within the assigned scope.","supported_scopes":["space","project"],"actions":["read","write","delete"]}),
        json!({"code":"USER","description":"Research creation and editing within the assigned scope.","supported_scopes":["space","project"],"actions":["read","write"]}),
    ]
}
