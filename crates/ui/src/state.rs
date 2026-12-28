use crate::transport::UiError;
use openmis_contracts::dto;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {
    Home,
    Login,
    LoginCallback,
    Compatibility,
    Handover(String),
    Operations,
    Operation(String),
    NotFound,
}
impl Route {
    pub fn parse(path: &str) -> Self {
        match path {
            "/" => Self::Home,
            "/login" => Self::Login,
            "/login/callback" => Self::LoginCallback,
            "/operations" => Self::Operations,
            "/compatibility" => Self::Compatibility,
            _ => match path
                .strip_prefix("/operations/")
                .or_else(|| path.strip_prefix("/handovers/"))
            {
                Some(id) if !id.is_empty() && !id.contains('/') && id.len() <= 1536 => {
                    match percent_encoding::percent_decode_str(id).decode_utf8() {
                        Ok(id) if !id.contains('\0') && id.len() <= 512 => {
                            if path.starts_with("/handovers/") {
                                Self::Handover(id.into_owned())
                            } else {
                                Self::Operation(id.into_owned())
                            }
                        }
                        _ => Self::NotFound,
                    }
                }
                _ => Self::NotFound,
            },
        }
    }
}
/// Every identity transition invalidates outstanding requests before clearing
/// views. Their late responses can never populate a different login's screen.
#[derive(Default, Clone)]
pub struct SessionGate {
    generation: u64,
}
impl SessionGate {
    pub fn begin(&mut self) -> u64 {
        self.invalidate();
        self.generation
    }
    pub fn invalidate(&mut self) {
        self.generation = self
            .generation
            .checked_add(1)
            .expect("session generation exhausted");
    }
    pub fn current(&self, generation: u64) -> bool {
        generation == self.generation
    }
}
#[derive(Clone)]
pub struct ReadySession {
    pub session: dto::Session,
    pub capabilities: dto::Capabilities,
}
impl ReadySession {
    pub fn negotiate(
        session: dto::Session,
        capabilities: dto::Capabilities,
    ) -> Result<Self, UiError> {
        if capabilities.api_version != "1" {
            return Err(UiError::Incompatible);
        }
        if !session.identity.active {
            return Err(UiError::SessionExpired);
        }
        // Browser credentials remain in an HttpOnly cookie. A future native
        // transport must keep bearer credentials in its trusted bridge.
        if matches!(
            session.access_token,
            openmis_contracts::values::Presence::Present(_)
        ) {
            return Err(UiError::Protocol);
        }
        Ok(Self {
            session,
            capabilities,
        })
    }
    pub fn supports(&self, operation: &str) -> bool {
        self.capabilities
            .operations
            .iter()
            .any(|id| id == operation)
    }
}
pub fn operation_label(state: &dto::OperationState) -> &'static str {
    use dto::OperationState::*;
    match state {
        Queued => "Queued for validation",
        Accepted => "Accepted",
        Preparing => "Preparing",
        Prepared => "Prepared",
        CommitDecided => "Commit decided",
        Committing => "Committing",
        Completed => "Completed",
        AbortDecided => "Stopping",
        Aborting => "Cleaning up",
        Failed => "Failed",
        Cancelled => "Cancelled",
        Recovering => "Recovering",
    }
}
pub fn operation_terminal(state: &dto::OperationState) -> bool {
    matches!(
        state,
        dto::OperationState::Completed
            | dto::OperationState::Failed
            | dto::OperationState::Cancelled
    )
}
