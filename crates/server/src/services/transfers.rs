//! Transfer admission and ownership, independent of byte transport. The injected
//! access adapter resolves native owners/storage and guided dataset requirements;
//! no request chooses a physical root or writes native metadata during staging.
mod api;
mod native;
pub use api::{TransferApi, TransferHttpServices, UploadReader};
mod creation;
mod representation;
mod stopping;
mod validation;
pub use native::{DatasetIncoming, NativeTransferAccess, NativeTransferDependencies};
use openmis_contracts::{Wire, dto};
use openmis_coordination::{
    control::ControlStore,
    transfers::{Create, Error, Owner, Transfer},
};
use openmis_domain::transfer::Limits;
use std::{future::Future, time::Duration};
pub use validation::manifest;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthorizedTarget {
    pub owner: Owner,
    pub resource: String,
}
/// Trusted native access port. Implementations must resolve replacement IDs and
/// parent IDs, validate lifecycle/type/placement, and authorize the exact published
/// process context for dataset registration. Rechecked again at publication.
pub trait TransferAccess: Send + Sync {
    /// Current read visibility for an existing transfer. Do not require write
    /// grants, the original replacement revision, or current schema eligibility:
    /// these can change after a transfer completes while its status stays valid.
    fn check_visibility(
        &self,
        actor: &str,
        transfer: &Transfer,
        now: i64,
    ) -> impl Future<Output = Result<(), Error>> + Send;
    fn authorize(
        &self,
        actor: &str,
        target: &dto::TransferTarget,
        now: i64,
    ) -> impl Future<Output = Result<AuthorizedTarget, Error>> + Send;
}
#[derive(Clone, Copy)]
pub struct TransferSettings {
    pub limits: Limits,
    pub lifetime_seconds: i64,
    pub max_pending: i64,
    pub max_concurrent: usize,
    pub deadline: Duration,
    pub epoch: i64,
}
pub struct TransferServices<A> {
    pub(super) control: ControlStore,
    access: A,
    pub(super) settings: TransferSettings,
    budget: tokio::sync::Semaphore,
}
impl<A: TransferAccess> TransferServices<A> {
    pub fn new(
        control: ControlStore,
        access: A,
        settings: TransferSettings,
    ) -> Result<Self, Error> {
        if !(1..=10_000).contains(&settings.limits.max_files)
            || !(1024..=8_388_608).contains(&settings.limits.max_manifest_bytes)
            || !(1..=604800).contains(&settings.lifetime_seconds)
            || !(1..=100_000).contains(&settings.max_pending)
            || !(1..=128).contains(&settings.max_concurrent)
            || settings.deadline.is_zero()
            || settings.deadline > Duration::from_secs(60)
            || settings.epoch <= 0
        {
            return Err(Error::Invalid);
        }
        Ok(Self {
            control,
            access,
            budget: tokio::sync::Semaphore::new(settings.max_concurrent),
            settings,
        })
    }
    pub async fn create(
        &self,
        actor: &str,
        key: &str,
        request: &dto::CreateTransferRequest,
        now: i64,
    ) -> Result<Transfer, Error> {
        let _slot = self.budget.try_acquire().map_err(|_| Error::Capacity)?;
        tokio::time::timeout(self.settings.deadline, async {
            let files = manifest(request, self.settings.limits)?;
            let identity = serde_json::from_str(&request.to_json().map_err(|_| Error::Invalid)?)
                .map_err(|_| Error::Invalid)?;
            if let Some(record) = self.control.transfer_by_key(actor, key).await? {
                self.access.check_visibility(actor, &record, now).await?;
                if record.identity != identity {
                    return Err(Error::Conflict);
                }
                return Ok(record);
            }
            let target = self.access.authorize(actor, &request.target, now).await?;
            let record = self
                .control
                .create_transfer(Create {
                    principal: actor,
                    key,
                    identity: &identity,
                    manifest: &files,
                    owner: &target.owner,
                    resource: &target.resource,
                    now,
                    lifetime_seconds: self.settings.lifetime_seconds,
                    epoch: self.settings.epoch,
                    max_pending: self.settings.max_pending,
                })
                .await?;
            if record.owner != target.owner || record.resource != target.resource {
                return Err(Error::Precondition);
            }
            Ok(record)
        })
        .await
        .map_err(|_| Error::Unavailable)?
    }
    pub async fn get(&self, actor: &str, id: &str, now: i64) -> Result<Transfer, Error> {
        let _slot = self.budget.try_acquire().map_err(|_| Error::Capacity)?;
        tokio::time::timeout(self.settings.deadline, async {
            let record = self.control.transfer(actor, id).await?;
            self.access.check_visibility(actor, &record, now).await?;
            Ok(record)
        })
        .await
        .map_err(|_| Error::Unavailable)?
    }
    /// Public status contains only retained control progress and published IDs.
    /// Reject a concurrent transition instead of mixing two status versions.
    pub async fn status(&self, actor: &str, id: &str, now: i64) -> Result<dto::Transfer, Error> {
        let _slot = self.budget.try_acquire().map_err(|_| Error::Capacity)?;
        tokio::time::timeout(self.settings.deadline, async {
            let record = self.control.transfer(actor, id).await?;
            self.access.check_visibility(actor, &record, now).await?;
            let checksums = self.control.transfer_checksums(actor, id).await?;
            let resources = self.control.transfer_published_resources(actor, id).await?;
            if self.control.transfer(actor, id).await?.version != record.version {
                return Err(Error::Unavailable);
            }
            representation::transfer(&record, checksums.as_ref(), resources.as_deref())
        })
        .await
        .map_err(|_| Error::Unavailable)?
    }
    /// Staging repeats the write-specific target selection around byte I/O.
    pub(super) async fn get_for_staging(
        &self,
        actor: &str,
        id: &str,
        now: i64,
    ) -> Result<Transfer, Error> {
        let _slot = self.budget.try_acquire().map_err(|_| Error::Capacity)?;
        tokio::time::timeout(self.settings.deadline, async {
            let record = self.control.transfer(actor, id).await?;
            let request = dto::CreateTransferRequest::from_json(&record.identity.to_string())
                .map_err(|_| Error::Unavailable)?;
            let selected = self.access.authorize(actor, &request.target, now).await?;
            if selected.owner != record.owner || selected.resource != record.resource {
                return Err(Error::Precondition);
            }
            Ok(record)
        })
        .await
        .map_err(|_| Error::Unavailable)?
    }
}
