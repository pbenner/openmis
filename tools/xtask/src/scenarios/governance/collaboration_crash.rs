//! Fixture-only abrupt coordinator crashes after public native admission.
use super::settings::{Action, Settings};
use openmis_coordination::coordinator::{
    CoordinatorError, CoordinatorEvent, CoordinatorObserver, CoordinatorPoint,
};
use serde_json::json;
use std::{
    fs::OpenOptions,
    io::Write,
    os::unix::fs::OpenOptionsExt,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

pub(super) struct Crash {
    point: String,
    operation: String,
    report: PathBuf,
    prepared: AtomicUsize,
    resolved: AtomicUsize,
}
impl Crash {
    pub fn from_settings(settings: &Settings) -> Result<Option<Arc<Self>>, String> {
        let Action::Dispatch {
            fault,
            crash_report,
            operation_id,
            ..
        } = &settings.action
        else {
            return Ok(None);
        };
        let Some(point) = fault
            .as_deref()
            .and_then(|v| v.strip_prefix("collaboration:"))
        else {
            return Ok(None);
        };
        if ![
            "intent_durable",
            "before_prepare",
            "after_first_prepare",
            "after_all_prepares",
            "after_decision",
            "after_first_resolution",
            "after_all_resolutions",
            "after_publication",
            "response_lost",
            "live_after_decision",
        ]
        .contains(&point)
        {
            return Err("Unknown public collaboration crash point".into());
        }
        let report = crash_report
            .as_ref()
            .ok_or("Explicit collaboration crash evidence required")?;
        if !report.is_absolute() || report.exists() || !report.parent().is_some_and(|p| p.is_dir())
        {
            return Err("Fresh absolute collaboration crash evidence required".into());
        }
        Ok(Some(Arc::new(Self {
            point: point.into(),
            operation: operation_id.clone(),
            report: report.clone(),
            prepared: AtomicUsize::new(0),
            resolved: AtomicUsize::new(0),
        })))
    }
    fn terminate(&self, observed: &str, resource: Option<&str>) -> Result<(), String> {
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(&self.report)
            .map_err(|_| "Cannot create collaboration crash evidence")?;
        let paused = self.point == "live_after_decision";
        let body=serde_json::to_vec(&json!({"format":"openmis.collaboration-crash/1","fixture_only":true,"operation_id":self.operation,"requested_point":self.point,"observed_point":observed,"resource":resource,"pid":std::process::id(),"termination":if paused {"awaiting_physical_fence"} else {"process_exit_without_unwinding"},"exit_code":if paused {None} else {Some(86)}})).map_err(|_|"Cannot encode crash observation")?;
        file.write_all(&body)
            .and_then(|()| file.sync_all())
            .map_err(|_| "Cannot synchronize crash evidence")?;
        std::fs::File::open(
            self.report
                .parent()
                .ok_or("Crash evidence parent unavailable")?,
        )
        .and_then(|f| f.sync_all())
        .map_err(|_| "Cannot synchronize crash evidence directory")?;
        if paused {
            // The controller observes a live owner, stops its heartbeat and
            // fences the whole generation. Expiry cannot release this writer.
            std::thread::sleep(std::time::Duration::from_secs(1800));
            return Err("Live owner fixture exceeded its fencing deadline".into());
        }
        std::process::exit(86)
    }
    pub fn completed(&self, point: &str) -> Result<(), String> {
        if self.point == point {
            self.terminate(point, None)?;
        }
        Ok(())
    }
}
impl CoordinatorObserver for Crash {
    fn reached(&self, event: &CoordinatorEvent<'_>) -> Result<(), CoordinatorError> {
        if event.operation_id != self.operation {
            return Err(CoordinatorError::Invalid);
        }
        let first_prepare = event.point == CoordinatorPoint::ParticipantPrepared
            && self.prepared.fetch_add(1, Ordering::SeqCst) == 0;
        let first_resolution = event.point == CoordinatorPoint::ParticipantResolved
            && self.resolved.fetch_add(1, Ordering::SeqCst) == 0;
        let reached = match self.point.as_str() {
            "intent_durable" => event.point == CoordinatorPoint::IntentDurable,
            "before_prepare" => event.point == CoordinatorPoint::BeforeParticipantPrepare,
            "after_first_prepare" => first_prepare,
            "after_all_prepares" => event.point == CoordinatorPoint::BeforeDecision,
            "after_decision" | "live_after_decision" => {
                event.point == CoordinatorPoint::DecisionCommitted
            }
            "after_first_resolution" => first_resolution,
            "after_all_resolutions" => event.point == CoordinatorPoint::AllParticipantsResolved,
            _ => false,
        };
        if reached {
            self.terminate(&format!("{:?}", event.point), event.resource)
                .map_err(|_| CoordinatorError::Unavailable)?;
        }
        Ok(())
    }
}
