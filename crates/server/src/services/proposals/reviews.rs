//! Only evidence references cross the client boundary. Trusted source facts are
//! fetched afresh and recorded against a locked, unchanged proposal revision.
use super::*;
use crate::review::{
    authority::AuthorityBindings,
    verifier::{ReviewError, SourceReviewer, Verifier},
};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Check {
    candidate_revision: String,
    evidence_uris: Vec<String>,
}
fn review_error(error: ReviewError) -> Error {
    match error {
        ReviewError::Invalid | ReviewError::Rejected => Error::Invalid,
        ReviewError::Capacity => Error::Capacity,
        ReviewError::Stale | ReviewError::Configuration | ReviewError::Unavailable => {
            Error::Unavailable
        }
    }
}
impl<A: ProposalAccess> ProposalServices<A> {
    pub async fn check_reviews<S: SourceReviewer>(
        &self,
        request: OperationRequest,
        verifier: &Verifier<S>,
        now: i64,
    ) -> Result<OperationRecord, Error> {
        let _slot = self.budget.try_acquire().map_err(|_| Error::Capacity)?;
        tokio::time::timeout(self.deadline, self.check_in(request, verifier, now))
            .await
            .map_err(|_| Error::Unavailable)?
    }
    async fn check_in<S: SourceReviewer>(
        &self,
        request: OperationRequest,
        verifier: &Verifier<S>,
        now: i64,
    ) -> Result<OperationRecord, Error> {
        let authorization_revision = self.control.proposal_read_revision().await?;
        if request.identity.operation_id != "check_schema_proposal_review" {
            return Err(Error::Invalid);
        }
        let text = request.identity.payload.to_string();
        if text.len() > 512 * 1024 {
            return Err(Error::Capacity);
        }
        dto::CheckSchemaReviewRequest::from_json(&text).map_err(|_| Error::Invalid)?;
        let check: Check = serde_json::from_str(&text).map_err(|_| Error::Invalid)?;
        let id = &request.identity.target;
        let expected = request
            .identity
            .preconditions
            .get(id)
            .ok_or(Error::Precondition)?;
        if request.identity.preconditions.len() != 1 {
            return Err(Error::Invalid);
        }
        let proposal = self.read(&request.principal, id, None, now).await?;
        self.access
            .authorize(&request.principal, Action::Write, Some(&proposal), now)
            .await?;
        // Replay is a historical receipt, never new approval for activation.
        if let Some(receipt) = self.control.management_replay(&request).await? {
            return Ok(receipt);
        }
        if &proposal.revision != expected || proposal.candidate.revision != check.candidate_revision
        {
            return Err(Error::Precondition);
        }
        if proposal.lineage.release_ids.len() > 512 {
            return Err(Error::Capacity);
        }
        let mut releases = Vec::new();
        for id in &proposal.lineage.release_ids {
            releases.push(
                self.control
                    .catalog_release(id)
                    .await
                    .map_err(|_| Error::Unavailable)?
                    .ok_or(Error::Unavailable)?,
            );
        }
        let bindings = AuthorityBindings::from_releases(&releases).map_err(review_error)?;
        // Observation time comes from the service clock, never from a caller.
        let observed_at = chrono::Utc::now().timestamp_micros();
        let report = verifier
            .verify(&proposal, &bindings, &check.evidence_uris, observed_at)
            .await
            .map_err(review_error)?;
        if report.approved() {
            verifier
                .fresh_approval(
                    &proposal,
                    &bindings,
                    report.facts(),
                    chrono::Utc::now().timestamp_micros(),
                )
                .map_err(review_error)?;
        }
        self.access
            .authorize(&request.principal, Action::Write, Some(&proposal), now)
            .await?;
        let command = ProposalCommand::Review {
            id: proposal.id,
            expected_revision: expected.clone(),
            candidate: proposal.candidate,
            state: report.state(),
            facts: report.facts().to_vec(),
            actor: request.principal.clone(),
            authorization_revision,
        };
        Ok(self
            .control
            .execute_management(
                request,
                ManagementAction::Proposal(Box::new(command)),
                512 * 1024,
                |effect| {
                    let ManagementEffect::Proposal(proposal) = effect else {
                        return Err(ManagementError::Invalid);
                    };
                    representation::result(&proposal)
                },
            )
            .await?
            .operation)
    }
}
