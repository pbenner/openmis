//! Versioned workflow service. Strict wire decoding prevents metadata additions
//! from being hidden in process configuration; all writes have durable receipts.
mod access;
mod api;
mod reads;
pub use api::ProcessApi;
mod preview;
pub(crate) mod representation;
pub use access::NativeProcessAccess;
use openmis_contracts::{Wire, dto};
use openmis_coordination::{
    control::ControlStore,
    management::{ManagementAction, ManagementEffect, ManagementError},
    operation::{OperationRecord, OperationRequest},
    processes::ProcessCommand,
};
use openmis_domain::{
    authorization::Action,
    catalog::CatalogRelease,
    metadata::bundle::ModelBundle,
    process::{self, CatalogResolver, CatalogSelection, ProcessDraft, Workspace},
};
pub use preview::{NoProposalPreviews, PendingPreview, ProposalPreviews};
use std::{collections::BTreeMap, future::Future, time::Duration};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Invalid,
    NotFound,
    Forbidden,
    Precondition,
    Conflict,
    Unavailable,
    Capacity,
    PendingProposal,
    StaleCursor,
}
impl From<ManagementError> for Error {
    fn from(e: ManagementError) -> Self {
        match e {
            ManagementError::Invalid => Self::Invalid,
            ManagementError::NotFound => Self::NotFound,
            ManagementError::Precondition => Self::Precondition,
            ManagementError::Conflict => Self::Conflict,
            ManagementError::Unavailable => Self::Unavailable,
            ManagementError::Capacity => Self::Capacity,
        }
    }
}
/// Application-owned access adapter resolves current canonical workspace grants.
/// No role, policy or approval supplied by a process draft implements this port.
pub trait ProcessAccess: Send + Sync {
    fn authorize(
        &self,
        actor: &str,
        workspace: &Workspace,
        action: Action,
        now: i64,
    ) -> impl Future<Output = Result<(), Error>> + Send;
}
pub struct ProcessServices<A, P = NoProposalPreviews> {
    control: ControlStore,
    access: A,
    previews: P,
    deadline: Duration,
    budget: tokio::sync::Semaphore,
}
struct Selected(
    BTreeMap<String, (CatalogRelease, ModelBundle)>,
    Vec<PendingPreview>,
);
impl CatalogResolver for Selected {
    fn approved_release(&self, id: &str) -> Option<CatalogSelection<'_>> {
        self.0
            .get(id)
            .map(|(release, bundle)| CatalogSelection { release, bundle })
    }
    fn pending_release(&self, proposal: &str, base: &str) -> Option<&ModelBundle> {
        self.1
            .iter()
            .find(|p| p.proposal_id == proposal && p.base_release_ids.iter().any(|id| id == base))
            .map(|p| &p.bundle)
    }
}
impl<A: ProcessAccess> ProcessServices<A, NoProposalPreviews> {
    pub fn new(
        control: ControlStore,
        access: A,
        deadline: Duration,
        max_concurrent: usize,
    ) -> Result<Self, Error> {
        Self::with_previews(
            control,
            access,
            NoProposalPreviews,
            deadline,
            max_concurrent,
        )
    }
}
impl<A: ProcessAccess, P: ProposalPreviews> ProcessServices<A, P> {
    pub fn with_previews(
        control: ControlStore,
        access: A,
        previews: P,
        deadline: Duration,
        max_concurrent: usize,
    ) -> Result<Self, Error> {
        if deadline.is_zero()
            || deadline > Duration::from_secs(60)
            || !(1..=64).contains(&max_concurrent)
        {
            return Err(Error::Invalid);
        }
        Ok(Self {
            control,
            access,
            previews,
            deadline,
            budget: tokio::sync::Semaphore::new(max_concurrent),
        })
    }
    pub async fn get(
        &self,
        actor: &str,
        id: &str,
        revision: Option<&str>,
        now: i64,
    ) -> Result<dto::ProcessDefinition, Error> {
        let _slot = self.budget.try_acquire().map_err(|_| Error::Capacity)?;
        tokio::time::timeout(self.deadline, async {
            let before = self.control.process_read_revision().await?;
            let head = self.authorized_head(actor, id, revision, now).await?;
            let record = self.control.process_definition(id, revision).await?;
            let value = representation::definition(&record)?;
            if self
                .authorized_head(actor, id, revision, now)
                .await?
                .revision
                != head.revision
                || self.control.process_read_revision().await? != before
            {
                return Err(Error::Unavailable);
            }
            Ok(value)
        })
        .await
        .map_err(|_| Error::Unavailable)?
    }

    async fn validate(
        &self,
        actor: &str,
        draft: &ProcessDraft,
        publish: bool,
    ) -> Result<(), Error> {
        draft.validate_graph().map_err(|_| Error::Invalid)?;
        if publish && !draft.proposal_ids.is_empty() {
            return Err(Error::PendingProposal);
        }
        let previews = self.previews.load(actor, &draft.proposal_ids).await?;
        preview::validate(draft, &previews)?;
        let mut selected = Selected(BTreeMap::new(), previews);
        let mut total = 0;
        for id in &draft.schema_release_ids {
            let release = self
                .control
                .catalog_release(id)
                .await
                .map_err(|_| Error::Unavailable)?
                .ok_or(Error::NotFound)?;
            let document = self
                .control
                .catalog_document(id)
                .await
                .map_err(|_| Error::Unavailable)?
                .ok_or(Error::NotFound)?;
            total += document.len();
            if total > 512 * 1024 * 1024 {
                return Err(Error::Capacity);
            }
            let bundle = crate::model_bundle::parse(&document).map_err(|_| Error::Unavailable)?;
            selected.0.insert(id.clone(), (release, bundle));
        }
        process::compose(draft, &selected, publish).map_err(|_| Error::Invalid)?;
        Ok(())
    }
    pub async fn submit(
        &self,
        request: OperationRequest,
        now: i64,
    ) -> Result<OperationRecord, Error> {
        let _slot = self.budget.try_acquire().map_err(|_| Error::Capacity)?;
        tokio::time::timeout(self.deadline, self.submit_in(request, now))
            .await
            .map_err(|_| Error::Unavailable)?
    }
    async fn submit_in(
        &self,
        request: OperationRequest,
        now: i64,
    ) -> Result<OperationRecord, Error> {
        if request.identity.payload.to_string().len() > 4 * 1024 * 1024 {
            return Err(Error::Capacity);
        }
        let authorization_revision = self.control.process_read_revision().await?;
        let operation = request.identity.operation_id.as_str();
        let actor = &request.principal;
        let id = &request.identity.target;
        let (draft, old, expected) = match operation {
            "create_process" => {
                if id != "processes" || !request.identity.preconditions.is_empty() {
                    return Err(Error::Invalid);
                }
                (Some(decode_draft(&request.identity.payload)?), None, None)
            }
            "update_process" | "publish_process" => {
                let expected = request
                    .identity
                    .preconditions
                    .get(id)
                    .ok_or(Error::Precondition)?
                    .clone();
                if request.identity.preconditions.len() != 1 {
                    return Err(Error::Invalid);
                }
                let old = self.control.process_definition(id, None).await?;
                self.access
                    .authorize(actor, &old.draft.workspace, Action::Write, now)
                    .await?;
                let draft = if operation == "update_process" {
                    Some(decode_draft(&request.identity.payload)?)
                } else {
                    let input = dto::PublishProcessRequest::from_json(
                        &request.identity.payload.to_string(),
                    )
                    .map_err(|_| Error::Invalid)?;
                    if input.expected_draft_revision.0 != expected {
                        return Err(Error::Precondition);
                    }
                    None
                };
                (draft, Some(old), Some(expected))
            }
            _ => return Err(Error::Invalid),
        };
        if let Some(draft) = &draft {
            self.access
                .authorize(actor, &draft.workspace, Action::Write, now)
                .await?;
        }
        // Retry lookup precedes stale revision checks but always follows current
        // authorization. A moved process cannot leak through its old receipt.
        if let Some(receipt) = self.control.management_replay(&request).await? {
            if !self.visible_in(actor, &receipt, now).await? {
                return Err(Error::NotFound);
            }
            return Ok(receipt);
        }
        if let Some(old) = &old
            && expected.as_deref() != Some(&old.revision)
        {
            return Err(Error::Precondition);
        }
        let effective = draft
            .as_ref()
            .or_else(|| old.as_ref().map(|r| &r.draft))
            .ok_or(Error::Invalid)?;
        self.validate(actor, effective, operation == "publish_process")
            .await?;
        // Definition resolution can take time; recheck current grants before
        // admission. The transaction repeats catalog and locked head validation.
        self.access
            .authorize(actor, &effective.workspace, Action::Write, now)
            .await?;
        if let Some(old) = &old {
            self.access
                .authorize(actor, &old.draft.workspace, Action::Write, now)
                .await?;
        }
        let command = match operation {
            "create_process" => ProcessCommand::Create {
                draft: draft.ok_or(Error::Invalid)?,
                actor: actor.clone(),
                authorization_revision,
            },
            "update_process" => ProcessCommand::Update {
                id: id.clone(),
                expected_revision: expected.ok_or(Error::Precondition)?,
                draft: draft.ok_or(Error::Invalid)?,
                actor: actor.clone(),
                authorization_revision,
            },
            _ => ProcessCommand::Publish {
                id: id.clone(),
                expected_revision: expected.ok_or(Error::Precondition)?,
                actor: actor.clone(),
                authorization_revision,
            },
        };
        let principal = actor.clone();
        let admission = self
            .control
            .execute_management(
                request,
                ManagementAction::Process(Box::new(command)),
                4_194_304,
                |effect| {
                    let ManagementEffect::Process(record) = effect else {
                        return Err(ManagementError::Invalid);
                    };
                    representation::result(&record)
                },
            )
            .await?;
        if !self
            .visible_in(&principal, &admission.operation, now)
            .await?
        {
            return Err(Error::NotFound);
        }
        Ok(admission.operation)
    }
}
fn decode_draft(value: &serde_json::Value) -> Result<ProcessDraft, Error> {
    dto::ProcessDraftRequest::from_json(&value.to_string()).map_err(|_| Error::Invalid)?;
    serde_json::from_value(value.clone()).map_err(|_| Error::Invalid)
}
