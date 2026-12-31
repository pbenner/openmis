use super::{mutation::NativeMutation, *};
use crate::worker::{DispatchOutcome, JobDispatcher, WorkerError};
use openmis_coordination::{
    coordinator::{Coordinator, Execution},
    jobs::{JobClaim, JobQueue},
};
use std::{future::Future, sync::Arc, time::Duration};

/// A NOWAIT lock miss can occur before admission. Keep the claim and heartbeat
/// while retrying. An uncertain admission must be looked up by the same key
/// before rebuilding a plan, including before reporting exhaustion.
async fn admit_with_retry<A, R>(
    mut admit: impl FnMut() -> A,
    mut resume: impl FnMut() -> R,
) -> Result<Execution, CoordinatorError>
where
    A: Future<Output = Result<Execution, CoordinatorError>>,
    R: Future<Output = Result<Option<Execution>, CoordinatorError>>,
{
    let mut delays = [25, 50, 100, 200, 400].into_iter();
    loop {
        match admit().await {
            Err(CoordinatorError::Busy | CoordinatorError::Unavailable) => {}
            result => return result,
        }
        loop {
            let delay = delays.next();
            if let Some(ms) = delay {
                tokio::time::sleep(Duration::from_millis(ms)).await;
            }
            match resume().await {
                Ok(Some(execution)) => return Ok(execution),
                Ok(None) if delay.is_some() => break,
                // JobQueue::reject also locks and rechecks the live, unlinked claim.
                Ok(None) => {
                    return Err(CoordinatorError::Business("temporarily_unavailable".into()));
                }
                // If admission is uncertain, retry the lookup alone.
                Err(CoordinatorError::Busy | CoordinatorError::Unavailable) if delay.is_some() => {}
                Err(error) => return Err(error),
            }
        }
    }
}

pub struct NativeDispatcher {
    coordinator: Arc<Coordinator>,
    services: NativeServices,
    kinds: Vec<String>,
}
impl NativeDispatcher {
    pub fn new(coordinator: Arc<Coordinator>, services: NativeServices) -> Self {
        Self {
            coordinator,
            services,
            kinds: [
                "create_entity",
                "update_entity",
                "delete_entity",
                "restore_entity",
                "change_entity_lifecycle",
                "create_relation",
                "delete_relation",
            ]
            .into_iter()
            .map(str::to_owned)
            .collect(),
        }
    }
}
impl JobDispatcher for NativeDispatcher {
    fn kinds(&self) -> &[String] {
        &self.kinds
    }
    async fn dispatch(
        &self,
        _queue: JobQueue,
        claim: Arc<JobClaim>,
    ) -> Result<DispatchOutcome, WorkerError> {
        let execution = if let Some(id) = claim.operation_id() {
            self.coordinator.resume_decided(id, &self.services).await
        } else {
            let request = claim.request().map_err(|_| WorkerError::Protocol)?;
            admit_with_retry(
                || {
                    self.coordinator.execute_job(
                        &claim,
                        NativeMutation {
                            services: self.services.clone(),
                            request: request.clone(),
                            plan: None,
                            notification: None,
                            authorization: None,
                            guidance: None,
                        },
                        &self.services,
                    )
                },
                || self.coordinator.resume_existing_job(&claim, &self.services),
            )
            .await
        };
        match execution {
            Ok(Execution::Resolved(proof)) => {
                self.services
                    .publication
                    .publish(proof)
                    .await
                    .map_err(|_| WorkerError::QueueUnavailable)?;
                Ok(DispatchOutcome::Completed)
            }
            Ok(Execution::Replay(record)) if record.state.terminal() => {
                Ok(DispatchOutcome::Completed)
            }
            Ok(Execution::Replay(_) | Execution::Pending { .. }) => Ok(DispatchOutcome::Recovering),
            Err(CoordinatorError::Business(code)) => Ok(DispatchOutcome::Rejected(code)),
            Err(CoordinatorError::Invalid) => {
                Ok(DispatchOutcome::Rejected("invalid_request".into()))
            }
            Err(CoordinatorError::Precondition) => {
                Ok(DispatchOutcome::Rejected("precondition_failed".into()))
            }
            Err(CoordinatorError::Conflict) => Ok(DispatchOutcome::Rejected("conflict".into())),
            Err(CoordinatorError::StaleOwner) => Err(WorkerError::StaleOwnership),
            Err(_) => Err(WorkerError::QueueUnavailable),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::future::ready;

    fn pending() -> Execution {
        Execution::Pending {
            operation_id: "admitted".into(),
            error: CoordinatorError::Unavailable,
        }
    }

    #[tokio::test]
    async fn retry_only_while_unadmitted() {
        let mut attempts = 0;
        let mut probes = 0;
        let result = admit_with_retry(
            || {
                attempts += 1;
                ready(match attempts {
                    1 => Err(CoordinatorError::Busy),
                    2 => Err(CoordinatorError::Unavailable),
                    _ => Ok(pending()),
                })
            },
            || {
                probes += 1;
                ready(Ok(None))
            },
        )
        .await;
        assert!(matches!(result, Ok(Execution::Pending { .. })));
        assert_eq!((attempts, probes), (3, 2));
    }

    #[tokio::test]
    async fn uncertain_admission_resumes_or_stops_without_another_attempt() {
        for resumed in [Ok(Some(pending())), Err(CoordinatorError::StaleOwner)] {
            let mut probe = Some(resumed);
            let mut attempts = 0;
            let result = admit_with_retry(
                || {
                    attempts += 1;
                    ready(Err(CoordinatorError::Unavailable))
                },
                || ready(probe.take().unwrap()),
            )
            .await;
            assert_eq!(attempts, 1);
            assert!(matches!(
                result,
                Ok(Execution::Pending { .. }) | Err(CoordinatorError::StaleOwner)
            ));
        }
    }

    #[tokio::test]
    async fn lookup_outage_never_authorizes_a_new_attempt_or_rejection() {
        let mut attempts = 0;
        let mut probes = 0;
        let result = admit_with_retry(
            || {
                attempts += 1;
                ready(Err(CoordinatorError::Unavailable))
            },
            || {
                probes += 1;
                ready(Err(CoordinatorError::Unavailable))
            },
        )
        .await;
        assert_eq!((attempts, probes), (1, 6));
        assert!(matches!(result, Err(CoordinatorError::Unavailable)));
    }

    #[tokio::test]
    async fn stale_revision_is_never_rebased() {
        let result = admit_with_retry(
            || ready(Err(CoordinatorError::Precondition)),
            || ready(Ok(Some(pending()))),
        )
        .await;
        assert!(matches!(result, Err(CoordinatorError::Precondition)));
    }

    #[tokio::test]
    async fn persistent_contention_rejects_an_unlinked_job() {
        let mut probes = 0;
        let result = admit_with_retry(
            || ready(Err(CoordinatorError::Busy)),
            || {
                probes += 1;
                ready(Ok(None))
            },
        )
        .await;
        assert_eq!(probes, 6);
        assert!(
            matches!(result, Err(CoordinatorError::Business(code)) if code == "temporarily_unavailable")
        );
    }
}
