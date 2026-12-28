//! Bounded dispatch with durable leases. Local tasks are execution slots; the
//! control queue alone owns request identity, claims, progress and completion.
use openmis_coordination::jobs::{JobClaim, JobError, JobQueue};
use std::{collections::BTreeSet, fmt, future::Future, sync::Arc, time::Duration};
use tokio::{
    task::JoinSet,
    time::{Instant, MissedTickBehavior},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkerError {
    Invalid,
    QueueUnavailable,
    StaleOwnership,
    Interrupted,
    Deadline,
    DrainDeadline,
    Protocol,
}
impl fmt::Display for WorkerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Worker: {self:?}")
    }
}
impl std::error::Error for WorkerError {}
impl From<JobError> for WorkerError {
    fn from(error: JobError) -> Self {
        match error {
            JobError::StaleClaim => Self::StaleOwnership,
            JobError::Invalid | JobError::Conflict => Self::Protocol,
            _ => Self::QueueUnavailable,
        }
    }
}
#[derive(Debug, Clone, Copy)]
pub enum WorkerMode {
    Idle,
    Dispatch(i64),
    Recovery(i64),
}
#[derive(Debug, Clone, Copy)]
pub struct WorkerLimits {
    pub max_concurrent: usize,
    pub poll_interval: Duration,
    pub heartbeat_interval: Duration,
    pub job_deadline: Duration,
    pub shutdown_grace: Duration,
}
pub enum DispatchOutcome {
    Completed,
    Rejected(String),
    Recovering,
}
pub trait JobDispatcher: Send + Sync + 'static {
    /// Only verified, registered service operations may be claimed by this worker.
    fn kinds(&self) -> &[String];
    fn dispatch(
        &self,
        queue: JobQueue,
        claim: Arc<JobClaim>,
    ) -> impl Future<Output = Result<DispatchOutcome, WorkerError>> + Send;
}
/// No native service handlers are enabled before their compatibility gates pass.
pub struct NoHandlers;
impl JobDispatcher for NoHandlers {
    fn kinds(&self) -> &[String] {
        &[]
    }
    async fn dispatch(
        &self,
        _queue: JobQueue,
        _claim: Arc<JobClaim>,
    ) -> Result<DispatchOutcome, WorkerError> {
        Err(WorkerError::Protocol)
    }
}
pub struct Worker<D> {
    queue: JobQueue,
    owner: String,
    mode: WorkerMode,
    limits: WorkerLimits,
    dispatcher: Arc<D>,
}
impl<D: JobDispatcher> Worker<D> {
    pub fn new(
        queue: JobQueue,
        owner: String,
        mode: WorkerMode,
        limits: WorkerLimits,
        dispatcher: Arc<D>,
    ) -> Result<Self, WorkerError> {
        let kinds = dispatcher.kinds();
        if owner.is_empty()
            || owner.len() > 128
            || !(1..=64).contains(&limits.max_concurrent)
            || limits.poll_interval.is_zero()
            || limits.poll_interval > Duration::from_secs(60)
            || limits.heartbeat_interval.is_zero()
            || limits.heartbeat_interval > Duration::from_secs(u64::from(queue.lease_seconds())) / 3
            || limits.job_deadline.is_zero()
            || limits.job_deadline > Duration::from_secs(86_400)
            || limits.shutdown_grace.is_zero()
            || limits.shutdown_grace > Duration::from_secs(3600)
            || kinds.len() > 256
            || kinds.iter().any(|k| k.is_empty() || k.len() > 128)
            || kinds.iter().collect::<BTreeSet<_>>().len() != kinds.len()
            || matches!(mode,WorkerMode::Dispatch(epoch)|WorkerMode::Recovery(epoch) if epoch<=0)
        {
            return Err(WorkerError::Invalid);
        }
        Ok(Self {
            queue,
            owner,
            mode,
            limits,
            dispatcher,
        })
    }
    pub async fn run<F: Future<Output = ()>>(self, shutdown: F) -> Result<(), WorkerError> {
        if matches!(self.mode, WorkerMode::Idle) || self.dispatcher.kinds().is_empty() {
            shutdown.await;
            return Ok(());
        }
        if let WorkerMode::Recovery(epoch) = self.mode {
            queue_io(&self.queue, self.queue.reclaim_fenced(epoch)).await?;
        }
        let mut shutdown = Box::pin(shutdown);
        let mut running = JoinSet::new();
        let mut poll = tokio::time::interval(self.limits.poll_interval);
        poll.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut unavailable = false;
        loop {
            tokio::select! {
                biased;
                _=&mut shutdown=>break,
                result=running.join_next(),if !running.is_empty()=>report(result),
                _=poll.tick()=> {
                    // This only acknowledges already terminal receipts, never
                    // makes a stale running lease eligible for fresh dispatch.
                    if queue_io(&self.queue,self.queue.reconcile_terminal(64)).await.is_err() {continue;}
                    while running.len()<self.limits.max_concurrent {
                        let claim=match self.mode {
                            WorkerMode::Dispatch(epoch)=>queue_io(&self.queue,self.queue.claim(epoch,&self.owner,self.dispatcher.kinds())).await,
                            WorkerMode::Recovery(epoch)=>queue_io(&self.queue,self.queue.claim_recovery(epoch,&self.owner,self.dispatcher.kinds())).await,
                            WorkerMode::Idle=>unreachable!(),
                        };
                        let claim=match claim {
                            Ok(Some(claim))=>{unavailable=false;claim},
                            Ok(None)|Err(JobError::Capacity)=>break,
                            Err(JobError::Unavailable)=>{if !unavailable {tracing::warn!(target:"openmis_server",code="job_queue_unavailable","worker_poll_deferred");unavailable=true;}break;},
                            Err(error)=>return Err(error.into()),
                        };
                        let queue=self.queue.clone();let dispatcher=self.dispatcher.clone();let limits=self.limits;
                        running.spawn(async move {run_claim(queue,Arc::new(claim),dispatcher,limits).await});
                    }
                }
            }
        }
        if tokio::time::timeout(self.limits.shutdown_grace, async {
            while let Some(result) = running.join_next().await {
                report(Some(result));
            }
        })
        .await
        .is_err()
        {
            running.abort_all();
            return Err(WorkerError::DrainDeadline);
        }
        Ok(())
    }
}
fn report(result: Option<Result<Result<(), WorkerError>, tokio::task::JoinError>>) {
    if !matches!(result, Some(Ok(Ok(())))) {
        tracing::warn!(target:"openmis_server",code="job_requires_recovery","worker_dispatch_incomplete");
    }
}
async fn queue_io<T>(
    queue: &JobQueue,
    future: impl Future<Output = Result<T, JobError>>,
) -> Result<T, JobError> {
    let budget =
        (Duration::from_secs(u64::from(queue.lease_seconds())) / 3).min(Duration::from_secs(5));
    tokio::time::timeout(budget, future)
        .await
        .map_err(|_| JobError::Unavailable)?
}
async fn run_claim<D: JobDispatcher>(
    queue: JobQueue,
    claim: Arc<JobClaim>,
    dispatcher: Arc<D>,
    limits: WorkerLimits,
) -> Result<(), WorkerError> {
    let mut dispatched = Box::pin(dispatcher.dispatch(queue.clone(), claim.clone()));
    let mut heartbeat = tokio::time::interval(limits.heartbeat_interval);
    heartbeat.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let until = Instant::now() + limits.job_deadline;
    let deadline = tokio::time::sleep_until(until);
    tokio::pin!(deadline);
    let result = loop {
        tokio::select! {
            biased;
            _=&mut deadline=>break Err(WorkerError::Deadline),
            result=&mut dispatched=>break result,
            _=heartbeat.tick()=>match tokio::time::timeout_at(until,queue_io(&queue,queue.heartbeat(&claim,None))).await {
                Ok(Ok(_))=>{},Ok(Err(error))=>break Err(error.into()),Err(_)=>break Err(WorkerError::Deadline),
            },
        }
    };
    drop(dispatched);
    let result = match result {
        Ok(DispatchOutcome::Completed) => queue_io(&queue, queue.finish(&claim))
            .await
            .map(|_| ())
            .map_err(Into::into),
        Ok(DispatchOutcome::Rejected(code)) => queue_io(&queue, queue.reject(&claim, &code))
            .await
            .map(|_| ())
            .map_err(Into::into),
        Ok(DispatchOutcome::Recovering) => Err(WorkerError::Interrupted),
        Err(error) => Err(error),
    };
    if result.is_err() {
        let _retained = queue_io(&queue, queue.interrupted(&claim)).await;
    }
    result
}
