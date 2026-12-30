//! Diagnostics preserve typed API problems without rendering credentials or request bodies.
use openmis_contracts::dto;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug)]
pub enum Error {
    Configuration(&'static str),
    Problem(Box<dto::Problem>),
    Transport {
        operation: &'static str,
    },
    Timeout {
        operation: &'static str,
    },
    Protocol {
        schema: &'static str,
        path: String,
    },
    UnsupportedVariant {
        schema: &'static str,
    },
    UnsupportedVersion,
    UnsupportedOperation(&'static str),
    ResponseTooLarge,
    InvalidRange,
    InvalidChunk,
    ResultPruned(dto::OperationResultIdentity),
    OperationCancelled(String),
    ChecksumMismatch {
        file_key: String,
        index: Option<u64>,
    },
    TransferUnavailable(dto::TransferState),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Configuration(setting) => write!(f, "Invalid client setting: {setting}"),
            Self::Problem(problem) => write!(
                f,
                "OpenMIS request failed: HTTP {} ({}, trace {})",
                problem.status, problem.code, problem.trace_id
            ),
            Self::Transport { operation } => write!(f, "Transport failed for {operation}"),
            Self::Timeout { operation } => write!(
                f,
                "Request budget expired for {operation}; accepted work is not cancelled"
            ),
            Self::Protocol { schema, path } => {
                write!(f, "Invalid response/request for {schema} at {path}")
            }
            Self::UnsupportedVariant { schema } => {
                write!(f, "Unsupported required variant in {schema}")
            }
            Self::UnsupportedVersion => f.write_str("Unsupported OpenMIS API version"),
            Self::UnsupportedOperation(name) => write!(f, "Server does not advertise {name}"),
            Self::ResponseTooLarge => f.write_str("Response exceeds the configured byte budget"),
            Self::InvalidRange => f.write_str("Invalid or mismatched download range"),
            Self::ResultPruned(_) => {
                f.write_str("Completed result was pruned; retained identity is available")
            }
            Self::OperationCancelled(_) => f.write_str("Operation was cancelled"),
            Self::ChecksumMismatch { .. } => {
                f.write_str("Local data differs from the declared file or received chunk")
            }
            Self::TransferUnavailable(_) => {
                f.write_str("Transfer does not accept uploads in its current state")
            }
            Self::InvalidChunk => f.write_str("Chunk length or checksum is invalid"),
        }
    }
}
impl std::error::Error for Error {}
