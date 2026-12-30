use crate::transport::UiError;
use openmis_contracts::dto;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {
    Home,
    Access,
    Workspace,
    Records,
    Transfers,
    NewTransfer,
    Transfer(String),
    NewRecord {
        kind: String,
    },
    Record {
        kind: String,
        id: String,
    },
    EditRecord {
        kind: String,
        id: String,
    },
    Login,
    LoginCallback,
    Compatibility,
    Handover(String),
    Operations,
    Operation(String),
    Schemata,
    Schema(String),
    Processes,
    NewProcess,
    Process {
        id: String,
        revision: Option<String>,
    },
    SchemaProposals,
    NewSchemaProposal,
    SchemaProposal {
        id: String,
        revision: Option<String>,
    },
    Models,
    Model(String),
    ModelApplications,
    NewModelPreview,
    ModelPreview(String),
    NotFound,
}
impl Route {
    pub fn parse(path: &str) -> Self {
        match path {
            "/" => Self::Home,
            "/access" => Self::Access,
            "/workspace" => Self::Workspace,
            "/records" => Self::Records,
            "/transfers" => Self::Transfers,
            "/transfers/new" => Self::NewTransfer,
            "/login" => Self::Login,
            "/login/callback" => Self::LoginCallback,
            "/operations" => Self::Operations,
            "/compatibility" => Self::Compatibility,
            "/models" => Self::Models,
            "/model-applications" => Self::ModelApplications,
            "/model-previews/new" => Self::NewModelPreview,
            "/schemata" => Self::Schemata,
            "/schema-proposals" => Self::SchemaProposals,
            "/schema-proposals/new" => Self::NewSchemaProposal,
            "/processes" => Self::Processes,
            "/processes/new" => Self::NewProcess,
            path if path.starts_with("/records/") => {
                let parts: Vec<_> = path.split('/').collect();
                let decode = |id: &str| {
                    percent_encoding::percent_decode_str(id)
                        .decode_utf8()
                        .ok()
                        .filter(|s| !s.is_empty() && s.len() <= 512 && !s.contains('\0'))
                        .map(|s| s.into_owned())
                };
                match parts.as_slice() {
                    ["", "records", kind, "create"] if crate::records::kind(kind).is_some() => {
                        Self::NewRecord {
                            kind: (*kind).into(),
                        }
                    }
                    ["", "records", kind, "id", id] if crate::records::kind(kind).is_some() => {
                        decode(id)
                            .map(|id| Self::Record {
                                kind: (*kind).into(),
                                id,
                            })
                            .unwrap_or(Self::NotFound)
                    }
                    ["", "records", kind, "id", id, "edit"]
                        if crate::records::kind(kind).is_some() =>
                    {
                        decode(id)
                            .map(|id| Self::EditRecord {
                                kind: (*kind).into(),
                                id,
                            })
                            .unwrap_or(Self::NotFound)
                    }
                    _ => Self::NotFound,
                }
            }
            path if path.starts_with("/schema-proposals/") => {
                match Self::parse(&format!(
                    "/processes/{}",
                    path.strip_prefix("/schema-proposals/")
                        .expect("matched proposal prefix")
                )) {
                    Self::Process { id, revision } => Self::SchemaProposal { id, revision },
                    _ => Self::NotFound,
                }
            }
            path if path.starts_with("/processes/") => {
                let parts: Vec<_> = path
                    .strip_prefix("/processes/")
                    .expect("matched process prefix")
                    .split('/')
                    .collect();
                let decode = |s: &str| {
                    percent_encoding::percent_decode_str(s)
                        .decode_utf8()
                        .ok()
                        .filter(|s| !s.is_empty() && s.len() <= 512 && !s.contains('\0'))
                        .map(|s| s.into_owned())
                };
                match parts.as_slice() {
                    [id] => decode(id)
                        .map(|id| Self::Process { id, revision: None })
                        .unwrap_or(Self::NotFound),
                    [id, "revisions", revision] => match (decode(id), decode(revision)) {
                        (Some(id), Some(revision)) => Self::Process {
                            id,
                            revision: Some(revision),
                        },
                        _ => Self::NotFound,
                    },
                    _ => Self::NotFound,
                }
            }
            _ => match path
                .strip_prefix("/operations/")
                .or_else(|| path.strip_prefix("/handovers/"))
                .or_else(|| path.strip_prefix("/transfers/"))
                .or_else(|| path.strip_prefix("/schemata/"))
                .or_else(|| path.strip_prefix("/models/"))
                .or_else(|| path.strip_prefix("/model-previews/"))
            {
                Some(id) if !id.is_empty() && !id.contains('/') && id.len() <= 1536 => {
                    match percent_encoding::percent_decode_str(id).decode_utf8() {
                        Ok(id) if !id.contains('\0') && id.len() <= 512 => {
                            if path.starts_with("/transfers/") {
                                Self::Transfer(id.into_owned())
                            } else if path.starts_with("/handovers/") {
                                Self::Handover(id.into_owned())
                            } else if path.starts_with("/models/") {
                                Self::Model(id.into_owned())
                            } else if path.starts_with("/model-previews/") {
                                Self::ModelPreview(id.into_owned())
                            } else if path.starts_with("/schemata/") {
                                Self::Schema(id.into_owned())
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
