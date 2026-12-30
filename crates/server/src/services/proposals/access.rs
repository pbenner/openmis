//! Proposal authorship permits drafting only. No local role is source approval.
use super::{Error, ProposalAccess};
use openmis_compatibility::openbis_7_0::access::AccessDirectory;
use openmis_coordination::{control::ControlStore, management::ManagementError};
use openmis_domain::{
    authorization::{self, Action, Role},
    proposal::Proposal,
};

pub struct NativeProposalAccess {
    control: ControlStore,
    access: AccessDirectory,
}
impl NativeProposalAccess {
    pub fn new(control: ControlStore, access: AccessDirectory) -> Self {
        Self { control, access }
    }
}
impl ProposalAccess for NativeProposalAccess {
    async fn authorize(
        &self,
        actor: &str,
        action: Action,
        proposal: Option<&Proposal>,
        now: i64,
    ) -> Result<(), Error> {
        let allowed = self
            .control
            .authorize_management(|| async {
                let Some(context) = self
                    .access
                    .current(actor)
                    .await
                    .map_err(|_| ManagementError::Unavailable)?
                else {
                    return Ok(false);
                };
                let clock = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_err(|_| ManagementError::Unavailable)?
                    .as_secs();
                let now = now.max(i64::try_from(clock).map_err(|_| ManagementError::Unavailable)?);
                if authorization::authorize_definition(&context, Action::Read, false, now).is_err()
                {
                    return Ok(false);
                }
                if action == Action::Read {
                    return Ok(true);
                }
                let admin = authorization::instance_administrator(&context, now);
                let writer = context.grants.iter().any(|g| {
                    authorization::valid_grant(g)
                        && matches!(g.role, Role::Admin | Role::PowerUser | Role::User)
                });
                Ok(action == Action::Write
                    && writer
                    && (admin || proposal.is_none_or(|p| p.proposer_id == actor)))
            })
            .await?;
        if allowed {
            Ok(())
        } else if action == Action::Read {
            Err(Error::NotFound)
        } else {
            Err(Error::Forbidden)
        }
    }
}
