//! Shared lease maintenance for production dispatch and isolated recovery drivers.
use super::{WorkerError, queue_io};
use openmis_coordination::jobs::{JobClaim, JobQueue};
use std::{future::Future, time::Duration};
use tokio::time::{Instant, MissedTickBehavior};

/// Keep one already admitted claim alive while bounded work runs. This cannot
/// revive an expired claim or acquire another generation's work. On failure the
/// caller retains the operation for reconciliation or physically fenced recovery.
pub async fn maintain_claim<T>(
    queue: &JobQueue,
    claim: &JobClaim,
    heartbeat_interval: Duration,
    job_deadline: Duration,
    work: impl Future<Output = T>,
) -> Result<T, WorkerError> {
    if heartbeat_interval.is_zero()
        || heartbeat_interval > Duration::from_secs(u64::from(queue.lease_seconds())) / 3
        || job_deadline.is_zero()
        || job_deadline > Duration::from_secs(86_400)
    {
        return Err(WorkerError::Invalid);
    }
    let mut work = Box::pin(work);
    let mut heartbeat = tokio::time::interval(heartbeat_interval);
    heartbeat.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let until = Instant::now() + job_deadline;
    let deadline = tokio::time::sleep_until(until);
    tokio::pin!(deadline);
    loop {
        tokio::select! {
            biased;
            _=&mut deadline=>return Err(WorkerError::Deadline),
            result=&mut work=>return Ok(result),
            _=heartbeat.tick()=>match tokio::time::timeout_at(until,queue_io(queue,queue.heartbeat(claim,None))).await {
                Ok(Ok(_))=>{},Ok(Err(error))=>return Err(error.into()),Err(_)=>return Err(WorkerError::Deadline),
            },
        }
    }
}
