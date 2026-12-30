use openmis_contracts::{Wire, dto};
use openmis_coordination::management::{ManagementError, ManagementResult};
use openmis_domain::proposal::Proposal;
use serde_json::json;
pub(crate) fn proposal(record: &Proposal) -> Result<dto::SchemaProposal, ManagementError> {
    let mut value =
        serde_json::to_value(&record.draft).map_err(|_| ManagementError::Unavailable)?;
    let mut evidence = Vec::new();
    for fact in &record.review_evidence {
        let verified = fact
            .verified_at_unix_micros
            .map(|t| {
                chrono::DateTime::from_timestamp_micros(t)
                    .map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Micros, true))
                    .ok_or(ManagementError::Unavailable)
            })
            .transpose()?;
        evidence.push(json!({"authority_id":fact.authority_id,"source_repository":fact.source_repository,"reviewer_id":fact.reviewer_id,"decision":fact.decision,"candidate_revision":fact.candidate_revision,"candidate_digest":fact.candidate_digest,"base_schema_release_ids":fact.base_schema_release_ids,"evidence_uri":fact.evidence_uri,"verification_state":fact.verification_state,"verified_at":verified,"policy_revision":fact.policy_revision}));
    }
    let fields = json!({"id":record.id,"revision":record.revision,"candidate_revision":record.candidate.revision,"candidate_digest":record.candidate.digest,"proposer_id":record.proposer_id,"authority_ids":record.lineage.authority_ids,"state":record.state,"review_evidence":evidence});
    value
        .as_object_mut()
        .ok_or(ManagementError::Unavailable)?
        .extend(
            fields
                .as_object()
                .ok_or(ManagementError::Unavailable)?
                .clone(),
        );
    dto::SchemaProposal::from_json(&value.to_string()).map_err(|_| ManagementError::Unavailable)
}
pub(super) fn result(record: &Proposal) -> Result<ManagementResult, ManagementError> {
    let proposal = proposal(record)?;
    let result = dto::OperationResult::from_json(
        &json!({"kind":"schema_proposal","value":proposal}).to_string(),
    )
    .map_err(|_| ManagementError::Unavailable)?;
    Ok(ManagementResult {
        body: result.to_json().map_err(|_| ManagementError::Unavailable)?,
        identity: json!({"kind":"schema_proposal","id":record.id,"revision":record.revision}),
    })
}
