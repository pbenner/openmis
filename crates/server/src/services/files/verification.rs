use super::{AfsCatalog, AfsCatalogSettings};
use crate::services::native::failure;
use openmis_compatibility::openbis_7_0::{
    afs::{AfsOwnerVerification, PlannedAfsOwners},
    storage::DatasetCreatedNotification,
};
use openmis_coordination::coordinator::CoordinatorError;
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Notification {
    id: i64,
    process: String,
    code: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AfsCatalogVerification {
    owners: Vec<AfsOwnerVerification>,
    notification: Option<Notification>,
}
pub(super) async fn require_no_index(
    c: &mut PgConnection,
    codes: &[String],
) -> Result<(), CoordinatorError> {
    let present: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM data_sets WHERE code=ANY($1))")
            .bind(codes)
            .fetch_one(c)
            .await
            .map_err(|_| CoordinatorError::Unavailable)?;
    if present {
        Err(CoordinatorError::Verification)
    } else {
        Ok(())
    }
}
impl AfsCatalogVerification {
    pub(super) fn capture(
        owners: &PlannedAfsOwners,
        notification: Option<&DatasetCreatedNotification>,
    ) -> Result<Self, CoordinatorError> {
        let owners = owners
            .owners()
            .iter()
            .map(|o| o.verification().map_err(failure))
            .collect::<Result<Vec<_>, _>>()?;
        let fresh: Vec<_> = owners.iter().filter(|o| o.created_dataset()).collect();
        let notification = match (fresh.as_slice(), notification) {
            ([], None) => None,
            ([owner], Some(message)) => Some(Notification {
                id: message.id(),
                process: message.process_id().into(),
                code: owner.dataset_code().into(),
            }),
            _ => return Err(CoordinatorError::Invalid),
        };
        Ok(Self {
            owners,
            notification,
        })
    }
    pub fn allocated_ids(&self) -> Result<Vec<String>, CoordinatorError> {
        let mut ids = Vec::new();
        for owner in &self.owners {
            if let Some(id) = owner.allocated_id().map_err(failure)? {
                ids.push(id);
            }
        }
        if let Some(message) = &self.notification {
            ids.extend([
                format!("native-message:{}", message.id),
                format!("native-message-process:{}", message.process),
            ]);
        }
        Ok(ids)
    }
    pub fn dataset_codes(&self) -> Vec<String> {
        self.owners
            .iter()
            .map(|o| o.dataset_code().to_owned())
            .collect()
    }
    pub async fn verify_main_in(
        &self,
        c: &mut PgConnection,
        committed: bool,
    ) -> Result<(), CoordinatorError> {
        if self.owners.is_empty() || self.owners.len() > 16 {
            return Err(CoordinatorError::Verification);
        }
        for owner in &self.owners {
            if !owner.verify_in(c, committed).await.map_err(failure)? {
                return Err(CoordinatorError::Verification);
            }
        }
        Ok(())
    }
    async fn verify_messages_in(
        &self,
        settings: &AfsCatalogSettings,
        messages: &mut PgConnection,
        committed: bool,
    ) -> Result<(), CoordinatorError> {
        settings
            .messages
            .identity
            .verify_in(messages)
            .await
            .map_err(|_| CoordinatorError::Verification)?;
        let fresh: Vec<_> = self.owners.iter().filter(|o| o.created_dataset()).collect();
        match (fresh.as_slice(), &self.notification) {
            ([], None) => {}
            ([owner], Some(message)) if message.code == owner.dataset_code() => {
                if !DatasetCreatedNotification::verify_in(
                    messages,
                    &settings.messages.identity,
                    message.id,
                    &message.process,
                    &message.code,
                    committed,
                )
                .await
                .map_err(failure)?
                {
                    return Err(CoordinatorError::Verification);
                }
            }
            _ => return Err(CoordinatorError::Verification),
        }
        Ok(())
    }
}
impl AfsCatalog {
    pub async fn verify_messages_in(
        &self,
        input: &AfsCatalogVerification,
        messages: &mut PgConnection,
        committed: bool,
    ) -> Result<(), CoordinatorError> {
        input
            .verify_messages_in(self.settings(), messages, committed)
            .await
    }
    pub async fn verify_pathinfo_in(
        &self,
        input: &AfsCatalogVerification,
        pathinfo: &mut PgConnection,
    ) -> Result<(), CoordinatorError> {
        self.settings()
            .pathinfo
            .identity
            .verify_in(pathinfo)
            .await
            .map_err(|_| CoordinatorError::Verification)?;
        require_no_index(pathinfo, &input.dataset_codes()).await
    }
}
