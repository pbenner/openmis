//! Session-scoped recovery intent contains metadata and request keys, never bytes or credentials.
use crate::{app::Context, browser, state::ReadySession, transport::UiError};
use openmis_contracts::dto;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Journal {
    pub creation_key: String,
    pub input: dto::CreateTransferRequest,
    pub transfer: Option<String>,
    pub finalize_key: String,
    pub finalize: Option<dto::FinalizeTransferRequest>,
    pub cancel_key: String,
}
impl Journal {
    pub fn new(input: dto::CreateTransferRequest) -> Result<Self, UiError> {
        Ok(Self {
            creation_key: browser::random_key()?,
            input,
            transfer: None,
            finalize_key: browser::random_key()?,
            finalize: None,
            cancel_key: browser::random_key()?,
        })
    }
}
#[derive(Clone)]
pub struct Store {
    prefix: String,
}
impl Store {
    pub fn new(context: &Context, ready: &ReadySession) -> Self {
        let scope = serde_json::to_string(&(
            &ready.capabilities.installation_id.0,
            &ready.session.identity.id.0,
            &context.bootstrap.api_base,
        ))
        .expect("strings");
        Self {
            prefix: format!("openmis.transfer.v1.{:x}", Sha256::digest(scope.as_bytes())),
        }
    }
    fn key(&self, id: Option<&str>) -> String {
        format!("{}.{}", self.prefix, id.unwrap_or("pending"))
    }
    pub fn load(&self, id: Option<&str>) -> Result<Option<Journal>, UiError> {
        let value = browser::window()?
            .session_storage()
            .map_err(|_| UiError::Configuration)?
            .ok_or(UiError::Configuration)?
            .get_item(&self.key(id))
            .map_err(|_| UiError::Configuration)?;
        value
            .map(|s| {
                if s.len() > 4 * 1024 * 1024 {
                    return Err(UiError::Capacity);
                }
                let journal: Journal = serde_json::from_str(&s).map_err(|_| UiError::Protocol)?;
                if id.is_some() && journal.transfer.as_deref() != id {
                    return Err(UiError::Protocol);
                }
                Ok(journal)
            })
            .transpose()
    }
    pub fn forget(&self, id: &str) -> Result<(), UiError> {
        browser::window()?
            .session_storage()
            .map_err(|_| UiError::Configuration)?
            .ok_or(UiError::Configuration)?
            .remove_item(&self.key(Some(id)))
            .map_err(|_| UiError::Configuration)
    }
    pub fn save(&self, journal: &Journal) -> Result<(), UiError> {
        let text = serde_json::to_string(journal).map_err(|_| UiError::Protocol)?;
        if text.len() > 4 * 1024 * 1024 {
            return Err(UiError::Capacity);
        }
        let storage = browser::window()?
            .session_storage()
            .map_err(|_| UiError::Configuration)?
            .ok_or(UiError::Configuration)?;
        storage
            .set_item(&self.key(journal.transfer.as_deref()), &text)
            .map_err(|_| UiError::Configuration)?;
        if journal.transfer.is_some() {
            storage
                .remove_item(&self.key(None))
                .map_err(|_| UiError::Configuration)?;
        }
        Ok(())
    }
}
