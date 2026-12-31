//! Index worker assembly/lifecycle; all settings come from the resolved config.
use crate::{config::SearchSettings, search::projection::ProjectionWorker};
use openmis_compatibility::openbis_7_0::records::index::IndexSource;
use openmis_coordination::{
    control::ControlStore,
    publication::{Publication, ReadLimits},
    search::SearchError,
};
use std::time::Duration;
pub(super) fn worker(
    control: ControlStore,
    native: sqlx::PgPool,
    settings: &SearchSettings,
) -> Result<ProjectionWorker, &'static str> {
    let deadline = Duration::from_secs(settings.deadline_seconds);
    let publication = Publication::new(
        control.clone(),
        ReadLimits {
            // Delta batches observe one exact record per ID plus access and
            // definitions. Full scans observe the five classes instead.
            max_resources: (usize::from(settings.batch_size) + 2).max(7),
            max_response_bytes: settings.max_native_bytes,
            max_active_reads: 1,
            max_wait: Duration::ZERO,
            poll_interval: Duration::from_millis(10),
            deadline,
        },
    )
    .map_err(|_| "search_publication_settings_invalid")?;
    let source = IndexSource::new(native, publication, settings.max_native_bytes, deadline)
        .map_err(|_| "search_source_settings_invalid")?;
    ProjectionWorker::new(control, source, settings.batch_size, settings.lease_seconds)
        .map_err(|_| "search_worker_settings_invalid")
}
pub(super) async fn run(
    worker: ProjectionWorker,
    poll_ms: u32,
    mut stop: tokio::sync::watch::Receiver<bool>,
) {
    let mut timer = tokio::time::interval(Duration::from_millis(u64::from(poll_ms)));
    timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut last = None;
    loop {
        tokio::select! { biased;
            result=stop.changed()=>{if result.is_err()||*stop.borrow(){break}},
            _=timer.tick()=>{
                let result=tokio::select!{biased;
                    result=stop.changed()=>{if result.is_err()||*stop.borrow(){break}else{continue}},
                    result=worker.tick()=>result,
                };
                let state=match result {Ok(())=>"available",Err(SearchError::Busy)=>"claimed_elsewhere",Err(SearchError::Unavailable|SearchError::Stale)=>"unavailable",Err(SearchError::Capacity)=>"capacity",Err(SearchError::Invalid)=>"invalid_projection"};
                if last!=Some(state) {tracing::info!(target:"openmis_server",state,"search_worker_state");last=Some(state);}
            },
        }
    }
}
