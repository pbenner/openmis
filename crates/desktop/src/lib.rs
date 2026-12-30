//! Native client boundaries. No database or server policy belongs in this crate.
pub mod bridge;
pub mod credentials;
pub mod login;
pub mod profiles;
pub mod shell;
pub mod transfers;
pub mod transport;

/// Deliberately bounded, non-secret diagnostics across the webview boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Error {
    Configuration,
    Forbidden,
    Capacity,
    Incompatible,
    CredentialStore,
    SessionExpired,
    LogoutIncomplete,
    LoginCallbackConfiguration,
    InvalidResponse,
    FileUnavailable,
    FileChanged,
    InvalidRange,
    Network,
    Cancelled,
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Configuration => "Check the selected profile and application directories.",
            Self::Forbidden => "This action is outside the selected profile or approved selection.",
            Self::Capacity => "The operation exceeds this client's supported limit.",
            Self::Incompatible => "This server needs a different version of the OpenMIS client.",
            Self::CredentialStore => "Unlock your operating system credential store and try again.",
            Self::SessionExpired => "Your session has ended. Sign in again to continue.",
            Self::LogoutIncomplete => "Signed out locally. The server or credential store could not confirm revocation. Check your connection and unlock the credential store before signing in again.",
            Self::LoginCallbackConfiguration => "Set the browser sign-in return address supplied by your administrator in this workspace's settings, and check that its local port is available.",
            Self::InvalidResponse => "The server returned a response this client cannot read.",
            Self::FileUnavailable => "The selected file is unavailable. Select it again.",
            Self::FileChanged => "The selected file changed. Select it again before resuming.",
            Self::InvalidRange => "The requested file range is invalid.",
            Self::Network => "The server could not be reached. Check the connection and try again.",
            Self::Cancelled => "The local action was cancelled.",
        })
    }
}
impl std::error::Error for Error {}
