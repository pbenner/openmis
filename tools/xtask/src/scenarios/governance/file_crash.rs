//! Abrupt process termination in the isolated native file harness. Evidence is
//! synchronized before exit; no stack unwinding or application cleanup runs.
use super::settings::{Action, Settings};
use openmis_coordination::{
    coordinator::{CoordinatorError, CoordinatorEvent, CoordinatorObserver, CoordinatorPoint},
    storage_participant::{StorageError, StorageObserver, StoragePoint},
};
use serde_json::json;
use std::{fs::OpenOptions, io::Write, os::unix::fs::OpenOptionsExt, path::PathBuf, sync::Arc};

pub(super) struct Crash {
    point: String,
    operation: String,
    report: PathBuf,
    main: String,
    pathinfo: String,
}
impl Crash {
    pub fn from_settings(settings: &Settings) -> Result<Option<Arc<Self>>, String> {
        let Action::Dispatch {
            fault,
            crash_report,
            operation_id,
            main_resource,
            ..
        } = &settings.action
        else {
            return Ok(None);
        };
        if fault
            .as_deref()
            .is_some_and(|v| v.starts_with("collaboration:"))
        {
            return Ok(None);
        }
        let Some(point) = fault.as_deref().and_then(|v| v.strip_prefix("files:")) else {
            if crash_report.is_some() {
                return Err("Crash evidence requires a file fault".into());
            }
            return Ok(None);
        };
        if ![
            "before_prepare",
            "after_first_prepare",
            "after_all_prepares",
            "after_staging_fsync",
            "after_decision",
            "after_main_commit",
            "after_pathinfo_commit",
            "after_storage_before_image",
            "after_storage_after_image",
            "after_publication",
            "response_lost",
        ]
        .contains(&point)
        {
            return Err("Unknown file crash point".into());
        }
        let files = settings
            .core
            .files
            .as_ref()
            .ok_or("File crash requires storage bindings")?;
        let report = crash_report
            .as_ref()
            .ok_or("Explicit crash report required")?;
        if !report.is_absolute() || report.exists() || !report.parent().is_some_and(|p| p.is_dir())
        {
            return Err("Fresh absolute crash report required".into());
        }
        Ok(Some(Arc::new(Self {
            point: point.into(),
            operation: operation_id.clone(),
            report: report.clone(),
            main: main_resource.clone(),
            pathinfo: files.pathinfo_resource.clone(),
        })))
    }
    fn terminate(&self, observed: &str, resource: Option<&str>) -> Result<(), ()> {
        let mut output = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&self.report)
            .map_err(|_| ())?;
        let body = serde_json::to_vec(&json!({"format":"openmis.file-crash/1", "fixture_only":true,
            "operation_id":self.operation,"requested_point":self.point,"observed_point":observed,
            "resource":resource,"pid":std::process::id(),"termination":"process_exit_without_unwinding","exit_code":86})).map_err(|_| ())?;
        output
            .write_all(&body)
            .and_then(|()| output.sync_all())
            .map_err(|_| ())?;
        std::fs::File::open(self.report.parent().ok_or(())?)
            .and_then(|f| f.sync_all())
            .map_err(|_| ())?;
        std::process::exit(86)
    }
    pub fn completed(&self, point: &str) -> Result<(), String> {
        if self.point == point {
            self.terminate(point, None)
                .map_err(|_| "Crash evidence unavailable".to_owned())?;
        }
        Ok(())
    }
}
impl CoordinatorObserver for Crash {
    fn reached(&self, event: &CoordinatorEvent<'_>) -> Result<(), CoordinatorError> {
        if event.operation_id != self.operation {
            return Err(CoordinatorError::Invalid);
        }
        let matches = match self.point.as_str() {
            "before_prepare" => event.point == CoordinatorPoint::BeforeParticipantPrepare,
            "after_first_prepare" => {
                event.point == CoordinatorPoint::ParticipantPrepared
                    && event.resource == Some(self.main.as_str())
            }
            "after_all_prepares" => event.point == CoordinatorPoint::BeforeDecision,
            "after_decision" => event.point == CoordinatorPoint::DecisionCommitted,
            "after_main_commit" => {
                event.point == CoordinatorPoint::ParticipantResolved
                    && event.resource == Some(self.main.as_str())
            }
            "after_pathinfo_commit" => {
                event.point == CoordinatorPoint::ParticipantResolved
                    && event.resource == Some(self.pathinfo.as_str())
            }
            _ => false,
        };
        if matches {
            self.terminate(&format!("{:?}", event.point), event.resource)
                .map_err(|_| CoordinatorError::Unavailable)?;
        }
        Ok(())
    }
}
impl StorageObserver for Crash {
    fn reached(&self, point: StoragePoint) -> Result<(), StorageError> {
        let matches = matches!(
            (self.point.as_str(), point),
            ("after_staging_fsync", StoragePoint::JournalPrepared)
                | ("after_storage_before_image", StoragePoint::BeforeImageMoved)
                | (
                    "after_storage_after_image",
                    StoragePoint::AfterImagePublished
                )
        );
        if matches {
            self.terminate(&format!("{point:?}"), None)
                .map_err(|_| StorageError::Unavailable)?;
        }
        Ok(())
    }
}
