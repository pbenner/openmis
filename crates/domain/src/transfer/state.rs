use super::Error;
use serde::{Deserialize, Serialize};
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Created,
    Uploading,
    Staged,
    Publishing,
    Committed,
    Cancelled,
    Expired,
    Failed,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    ChunkAccepted,
    Verified,
    PublicationStarted,
    Published,
    PublicationAborted,
    PublicationCancelled,
    PublicationExpired,
    Cancel,
    Expire,
    Fail,
}
impl State {
    /// Storage must additionally prove verified bytes, current ownership, expiry
    /// and the durable operation outcome. Events alone grant no I/O capability.
    pub fn apply(self, event: Event) -> Result<Self, Error> {
        use Event::*;
        Ok(match (self, event) {
            (Self::Created | Self::Uploading, ChunkAccepted) => Self::Uploading,
            (Self::Created | Self::Uploading, Verified) => Self::Staged,
            (Self::Staged, PublicationStarted) => Self::Publishing,
            (Self::Publishing, Published) => Self::Committed,
            (Self::Publishing, PublicationAborted) => Self::Failed,
            (Self::Publishing, PublicationCancelled) => Self::Cancelled,
            (Self::Publishing, PublicationExpired) => Self::Expired,
            (Self::Created | Self::Uploading | Self::Staged, Cancel) => Self::Cancelled,
            (Self::Created | Self::Uploading | Self::Staged, Expire) => Self::Expired,
            (Self::Created | Self::Uploading | Self::Staged, Fail) => Self::Failed,
            _ => return Err(Error::InvalidState),
        })
    }
    pub fn terminal(self) -> bool {
        matches!(
            self,
            Self::Committed | Self::Cancelled | Self::Expired | Self::Failed
        )
    }
}
