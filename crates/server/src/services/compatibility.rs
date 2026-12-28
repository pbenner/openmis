//! Administrator-only management. Public requests select installed profiles;
//! artifact/runtime/storage collectors are registered by trusted local assembly.
pub mod assessment;
mod representation;
use assessment::AssessmentSource;
use openmis_compatibility::openbis_7_0::access::AccessDirectory;
use openmis_contracts::{Wire, dto, values::Presence};
use openmis_coordination::{
    control::ControlStore,
    handover::{EvidenceNote, Family, HandoverRequest},
    management::{ManagementAction, ManagementEffect, ManagementError},
    operation::{OperationRecord, OperationRequest},
};
use openmis_domain::authorization::{AccessContext, instance_administrator};
use std::{collections::BTreeMap, sync::Arc, time::Duration};
use tokio::sync::Semaphore;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Forbidden,
    Invalid,
    MediaType,
    NotFound,
    Unsupported,
    Conflict,
    Precondition,
    Unavailable,
    Capacity,
}
impl From<ManagementError> for Error {
    fn from(e: ManagementError) -> Self {
        match e {
            ManagementError::Invalid => Self::Invalid,
            ManagementError::NotFound => Self::NotFound,
            ManagementError::Conflict => Self::Conflict,
            ManagementError::Precondition => Self::Precondition,
            ManagementError::Capacity => Self::Capacity,
            ManagementError::Unavailable => Self::Unavailable,
        }
    }
}
#[derive(Clone)]
pub struct CompatibilityServices {
    control: ControlStore,
    access: AccessDirectory,
    sources: BTreeMap<String, Arc<AssessmentSource>>,
    budget: Arc<Semaphore>,
    deadline: Duration,
    max_request_bytes: u32,
}
impl CompatibilityServices {
    pub fn new(
        control: ControlStore,
        access: AccessDirectory,
        sources: Vec<AssessmentSource>,
        deadline: Duration,
        max_request_bytes: u32,
    ) -> Result<Self, Error> {
        if deadline.is_zero()
            || deadline > Duration::from_secs(60)
            || !(1..=4_194_304).contains(&max_request_bytes)
            || sources.len() > 16
        {
            return Err(Error::Invalid);
        }
        let mut registered = BTreeMap::new();
        for source in sources {
            if registered
                .insert(source.profile_id().to_owned(), Arc::new(source))
                .is_some()
            {
                return Err(Error::Invalid);
            }
        }
        Ok(Self {
            control,
            access,
            sources: registered,
            budget: Arc::new(Semaphore::new(1)),
            deadline,
            max_request_bytes,
        })
    }
    pub fn profiles(&self) -> Vec<dto::CompatibilityProfileSummary> {
        self.sources
            .values()
            .map(|source| dto::CompatibilityProfileSummary {
                id: source.profile_id().into(),
                label: source.label(),
            })
            .collect()
    }
    pub fn assessment_available(&self) -> bool {
        !self.sources.is_empty()
    }
    pub async fn authorize(&self, context: &AccessContext, now: i64) -> Result<(), Error> {
        let authorized = self
            .control
            .authorize_management(|| async {
                let current = self
                    .access
                    .current(&context.identity.id)
                    .await
                    .map_err(|_| ManagementError::Unavailable)?;
                let current_time = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_err(|_| ManagementError::Unavailable)?
                    .as_secs();
                let now =
                    now.max(i64::try_from(current_time).map_err(|_| ManagementError::Unavailable)?);
                Ok(current.is_some_and(|c| instance_administrator(&c, now)))
            })
            .await?;
        if !authorized {
            return Err(Error::Forbidden);
        }
        Ok(())
    }
    pub async fn report(&self) -> Result<dto::CompatibilityReport, Error> {
        let value = self
            .control
            .latest_compatibility_report()
            .await?
            .ok_or(Error::NotFound)?;
        dto::CompatibilityReport::from_json(&value).map_err(|_| Error::Unavailable)
    }
    pub async fn handover(&self, id: &str) -> Result<dto::Handover, Error> {
        representation::handover(self.control.management_handover(id).await?).map_err(Into::into)
    }
    pub async fn submit(
        &self,
        request: OperationRequest,
        context: &AccessContext,
        now: i64,
    ) -> Result<OperationRecord, Error> {
        self.authorize(context, now).await?;
        if let Some(record) = self.control.management_replay(&request).await? {
            return Ok(record);
        }
        let action = match request.identity.operation_id.as_str() {
            "create_compatibility_assessment" => {
                let input = dto::CompatibilityAssessmentRequest::from_json(
                    &request.identity.payload.to_string(),
                )
                .map_err(|_| Error::Invalid)?;
                let source = self
                    .sources
                    .get(&input.profile_id)
                    .ok_or(Error::Unsupported)?;
                let _permit = self
                    .budget
                    .clone()
                    .try_acquire_owned()
                    .map_err(|_| Error::Capacity)?;
                let include_storage = !matches!(input.include_storage, Presence::Present(false));
                let document = tokio::time::timeout(self.deadline, source.collect(include_storage))
                    .await
                    .map_err(|_| Error::Unavailable)??;
                ManagementAction::Assessment {
                    profile_id: input.profile_id,
                    document,
                }
            }
            "create_handover" => {
                let input =
                    dto::CreateHandoverRequest::from_json(&request.identity.payload.to_string())
                        .map_err(|_| Error::Invalid)?;
                let expected_epoch = input
                    .expected_epoch
                    .0
                    .parse::<i64>()
                    .map_err(|_| Error::Invalid)?;
                // Enroll the initial physical legacy generation locally first.
                if expected_epoch == 0 {
                    return Err(Error::Conflict);
                }
                ManagementAction::CreateHandover(HandoverRequest {
                    target_family: match input.target_family {
                        dto::CreateHandoverRequestTargetFamily::Openbis => Family::Openbis,
                        dto::CreateHandoverRequestTargetFamily::Openmis => Family::Openmis,
                    },
                    expected_epoch,
                    compatibility_report_id: input.compatibility_report_id.0,
                })
            }
            "update_handover" => {
                let input =
                    dto::UpdateHandoverRequest::from_json(&request.identity.payload.to_string())
                        .map_err(|_| Error::Invalid)?;
                let etag = openmis_contracts::values::StrongEtag::parse(
                    request
                        .identity
                        .preconditions
                        .get("if-match")
                        .ok_or(Error::Invalid)?,
                )
                .map_err(|_| Error::Invalid)?;
                let revision = etag
                    .revision()
                    .strip_prefix("handover:")
                    .ok_or(Error::Precondition)?
                    .parse::<i64>()
                    .map_err(|_| Error::Precondition)?;
                if revision < 1 || etag.revision() != format!("handover:{revision}") {
                    return Err(Error::Precondition);
                }
                let id = request
                    .identity
                    .target
                    .strip_prefix("handover:")
                    .ok_or(Error::Invalid)?
                    .to_owned();
                match input.action {
                    dto::UpdateHandoverRequestAction::RecordEvidence => {
                        if !matches!(input.reason, Presence::Missing) {
                            return Err(Error::Invalid);
                        }
                        let Presence::Present(evidence) = input.evidence else {
                            return Err(Error::Invalid);
                        };
                        ManagementAction::Note {
                            id,
                            revision,
                            notes: evidence
                                .into_iter()
                                .map(|n| EvidenceNote {
                                    check: n.check,
                                    observed_value: n.observed_value,
                                    evidence_ref: n.evidence_ref,
                                    observed_at: n.observed_at.0,
                                })
                                .collect(),
                        }
                    }
                    dto::UpdateHandoverRequestAction::Advance => {
                        if !matches!(input.reason, Presence::Missing)
                            || !matches!(input.evidence, Presence::Missing)
                        {
                            return Err(Error::Invalid);
                        }
                        ManagementAction::Advance { id, revision }
                    }
                    dto::UpdateHandoverRequestAction::AbortBeforeActivation => {
                        if !matches!(input.evidence, Presence::Missing) {
                            return Err(Error::Invalid);
                        }
                        let Presence::Present(reason) = input.reason else {
                            return Err(Error::Invalid);
                        };
                        ManagementAction::Abort {
                            id,
                            revision,
                            reason,
                        }
                    }
                }
            }
            _ => return Err(Error::Invalid),
        };
        // Collection may be slow. Refresh native authorization before recording effects.
        self.authorize(context, now).await?;
        let admission = self
            .control
            .execute_management(
                request,
                action,
                self.max_request_bytes,
                representation::result,
            )
            .await?;
        Ok(admission.operation)
    }
}
pub fn known(operation: &str) -> bool {
    matches!(
        operation,
        "create_compatibility_assessment" | "create_handover" | "update_handover"
    )
}
