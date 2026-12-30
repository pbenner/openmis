//! Trusted maintenance service. Expiry registers stops; filesystem reclamation
//! requires the storage broker's separate physical-fencing proof.
use openmis_coordination::{
    control::ControlStore,
    storage_participant::{CleanupCursor, CleanupPage, StorageError, StorageParticipant},
    transfers::{Error, ExpiryCursor, StopError},
};
use std::{collections::BTreeMap, time::Duration};

pub struct ExpiryProgress {
    pub examined: usize,
    pub stopped: usize,
    pub retained: usize,
    pub next: Option<ExpiryCursor>,
}
pub struct TransferCleanup {
    control: ControlStore,
    epoch: i64,
    storage: BTreeMap<String, StorageParticipant>,
    budget: tokio::sync::Semaphore,
    deadline: Duration,
}
impl TransferCleanup {
    pub async fn new(
        control: ControlStore,
        epoch: i64,
        participants: Vec<StorageParticipant>,
        max_concurrent: usize,
        deadline: Duration,
    ) -> Result<Self, Error> {
        if epoch <= 0
            || !(1..=16).contains(&max_concurrent)
            || deadline.is_zero()
            || deadline > Duration::from_secs(60)
            || participants.len() > 256
        {
            return Err(Error::Invalid);
        }
        let installation = control
            .installation()
            .await
            .map_err(|_| Error::Unavailable)?
            .ok_or(Error::Unavailable)?;
        if installation.epoch != epoch {
            return Err(Error::StaleOwner);
        }
        let mut storage = BTreeMap::new();
        for participant in participants {
            if participant.epoch() != epoch
                || participant.installation() != installation.id
                || storage
                    .insert(participant.resource().to_owned(), participant)
                    .is_some()
            {
                return Err(Error::Invalid);
            }
        }
        Ok(Self {
            control,
            epoch,
            storage,
            budget: tokio::sync::Semaphore::new(max_concurrent),
            deadline,
        })
    }
    pub async fn expire(
        &self,
        now: i64,
        cursor: Option<ExpiryCursor>,
        limit: usize,
    ) -> Result<ExpiryProgress, Error> {
        let _slot = self.budget.try_acquire().map_err(|_| Error::Capacity)?;
        tokio::time::timeout(self.deadline, async {
            let page = self.control.expired_transfers(now, cursor, limit).await?;
            let mut progress = ExpiryProgress {
                examined: page.candidates.len(),
                stopped: 0,
                retained: 0,
                next: page.next,
            };
            for candidate in page.candidates {
                match self
                    .control
                    .expire_transfer(&candidate.principal, &candidate.id, self.epoch, now)
                    .await
                {
                    Ok(_) => progress.stopped += 1,
                    Err(StopError::TooLate | StopError::Transfer(Error::Conflict)) => {
                        progress.retained += 1
                    }
                    Err(StopError::Transfer(e)) => return Err(e),
                }
            }
            Ok(progress)
        })
        .await
        .map_err(|_| Error::Unavailable)?
    }
    pub async fn reclaim(
        &self,
        resource: &str,
        cursor: Option<CleanupCursor>,
        limit: usize,
        max_tree_entries: usize,
    ) -> Result<CleanupPage, StorageError> {
        let _slot = self.budget.try_acquire().map_err(|_| StorageError::Busy)?;
        let driver = self.storage.get(resource).ok_or(StorageError::Invalid)?;
        tokio::time::timeout(
            self.deadline,
            driver.cleanup_staging(cursor, limit, max_tree_entries),
        )
        .await
        .map_err(|_| StorageError::Unavailable)?
    }
}
