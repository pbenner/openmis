//! Inactive proposal editing and audit access. No approval flags, activation
//! credentials or source-maintainer claims are accepted by these draft APIs.
mod access;
mod api;
mod reads;
pub use api::{ProposalApi, ProposalHttpServices, ProposalView};
mod export;
mod preview;
pub(crate) mod representation;
mod reviews;
pub use access::NativeProposalAccess;
use openmis_contracts::{Wire, dto};
use openmis_coordination::{
    control::ControlStore,
    management::{ManagementAction, ManagementEffect, ManagementError},
    operation::{OperationRecord, OperationRequest},
    proposals::ProposalCommand,
};
use openmis_domain::{
    authorization::Action,
    proposal::{Proposal, ProposalDraft},
};
use std::{future::Future, sync::Arc, time::Duration};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Invalid,
    NotFound,
    Forbidden,
    Precondition,
    Conflict,
    Unavailable,
    Capacity,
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
pub trait ProposalAccess: Send + Sync {
    fn authorize(
        &self,
        actor: &str,
        action: Action,
        proposal: Option<&Proposal>,
        now: i64,
    ) -> impl Future<Output = Result<(), Error>> + Send;
}
pub struct ProposalServices<A> {
    control: ControlStore,
    access: A,
    deadline: Duration,
    budget: Arc<tokio::sync::Semaphore>,
}
impl<A: ProposalAccess> ProposalServices<A> {
    pub fn new(
        control: ControlStore,
        access: A,
        deadline: Duration,
        max_concurrent: usize,
    ) -> Result<Self, Error> {
        if deadline.is_zero()
            || deadline > Duration::from_secs(60)
            || !(1..=16).contains(&max_concurrent)
        {
            return Err(Error::Invalid);
        }
        Ok(Self {
            control,
            access,
            deadline,
            budget: Arc::new(tokio::sync::Semaphore::new(max_concurrent)),
        })
    }
    async fn read(
        &self,
        actor: &str,
        id: &str,
        revision: Option<&str>,
        now: i64,
    ) -> Result<Proposal, Error> {
        self.access
            .authorize(actor, Action::Read, None, now)
            .await?;
        let current = self.control.proposal_record(id, None).await?;
        self.access
            .authorize(actor, Action::Read, Some(&current), now)
            .await?;
        let checked = current.revision.clone();
        let record = if revision.is_some_and(|r| r != checked) {
            self.control.proposal_record(id, revision).await?
        } else {
            current
        };
        self.access
            .authorize(actor, Action::Read, Some(&record), now)
            .await?;
        if self
            .control
            .proposal_heads(None, Some(id), 1)
            .await?
            .pop()
            .ok_or(Error::NotFound)?
            .revision
            != checked
        {
            return Err(Error::Unavailable);
        }
        Ok(record)
    }
    pub async fn get(
        &self,
        actor: &str,
        id: &str,
        revision: Option<&str>,
        now: i64,
    ) -> Result<dto::SchemaProposal, Error> {
        let _slot = self.budget.try_acquire().map_err(|_| Error::Capacity)?;
        tokio::time::timeout(self.deadline, async {
            representation::proposal(&self.read(actor, id, revision, now).await?)
                .map_err(Into::into)
        })
        .await
        .map_err(|_| Error::Unavailable)?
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
        let authorization_revision = self.control.proposal_read_revision().await?;
        let operation = request.identity.operation_id.as_str();
        if !matches!(
            operation,
            "create_schema_proposal" | "update_schema_proposal"
        ) {
            return Err(Error::Invalid);
        }
        let actor = &request.principal;
        let id = &request.identity.target;
        self.access
            .authorize(actor, Action::Read, None, now)
            .await?;
        let text = request.identity.payload.to_string();
        if text.len() > 72 * 1024 * 1024 {
            return Err(Error::Capacity);
        }
        dto::SchemaProposalDraftRequest::from_json(&text).map_err(|_| Error::Invalid)?;
        let draft: ProposalDraft = serde_json::from_str(&text).map_err(|_| Error::Invalid)?;
        draft.validate().map_err(|_| Error::Invalid)?;
        let (old, expected) = if operation == "create_schema_proposal" {
            if id != "schema-proposals" || !request.identity.preconditions.is_empty() {
                return Err(Error::Invalid);
            }
            (None, None)
        } else {
            let expected = request
                .identity
                .preconditions
                .get(id)
                .ok_or(Error::Precondition)?
                .clone();
            if request.identity.preconditions.len() != 1 {
                return Err(Error::Invalid);
            }
            (Some(self.read(actor, id, None, now).await?), Some(expected))
        };
        self.access
            .authorize(actor, Action::Write, old.as_ref(), now)
            .await?;
        if let Some(receipt) = self.control.management_replay(&request).await? {
            let result_id = receipt
                .result_identity
                .as_ref()
                .and_then(|v| v.get("id"))
                .and_then(|v| v.as_str())
                .ok_or(Error::Unavailable)?;
            self.read(actor, result_id, None, now).await?;
            return Ok(receipt);
        }
        if let Some(old) = &old
            && expected.as_deref() != Some(&old.revision)
        {
            return Err(Error::Precondition);
        }
        self.access
            .authorize(actor, Action::Write, old.as_ref(), now)
            .await?;
        let command = if operation == "create_schema_proposal" {
            ProposalCommand::Create {
                draft,
                actor: actor.clone(),
                authorization_revision,
            }
        } else {
            ProposalCommand::Update {
                id: id.clone(),
                expected_revision: expected.ok_or(Error::Precondition)?,
                draft,
                actor: actor.clone(),
                authorization_revision,
            }
        };
        let admission = self
            .control
            .execute_management(
                request,
                ManagementAction::Proposal(Box::new(command)),
                72 * 1024 * 1024,
                |effect| {
                    let ManagementEffect::Proposal(proposal) = effect else {
                        return Err(ManagementError::Invalid);
                    };
                    representation::result(&proposal)
                },
            )
            .await?;
        Ok(admission.operation)
    }
}
