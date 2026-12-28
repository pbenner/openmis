use openmis_coordination::coordinator::{
    CoordinatorError, CoordinatorEvent, CoordinatorObserver, CoordinatorPoint,
};
use serde_json::{Value, json};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::Mutex,
    time::Duration,
};

pub struct Evidence {
    root: PathBuf,
    lock: Mutex<Option<String>>,
}
impl Evidence {
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.into(),
            lock: Mutex::new(None),
        }
    }
    pub fn event(
        &self,
        kind: &str,
        id: Option<&str>,
        resource: Option<&str>,
    ) -> Result<(), CoordinatorError> {
        let mut current = self
            .lock
            .lock()
            .map_err(|_| CoordinatorError::Unavailable)?;
        if let Some(id) = id {
            *current = Some(id.to_owned());
        }
        let mut file = OpenOptions::new()
            .append(true)
            .create(true)
            .mode(0o600)
            .open(self.root.join("events.jsonl"))
            .map_err(|_| CoordinatorError::Unavailable)?;
        writeln!(
            file,
            "{}",
            json!({"kind":kind,"operation_id":id,"resource":resource,"pid":std::process::id()})
        )
        .map_err(|_| CoordinatorError::Unavailable)?;
        file.sync_all().map_err(|_| CoordinatorError::Unavailable)
    }
    pub fn report(&self, name: &str, value: &Value) -> Result<(), CoordinatorError> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(self.root.join(name))
            .map_err(|_| CoordinatorError::Unavailable)?;
        file.write_all(&serde_json::to_vec_pretty(value).map_err(|_| CoordinatorError::Invalid)?)
            .map_err(|_| CoordinatorError::Unavailable)?;
        file.sync_all().map_err(|_| CoordinatorError::Unavailable)?;
        fs::File::open(&self.root)
            .and_then(|f| f.sync_all())
            .map_err(|_| CoordinatorError::Unavailable)
    }
    pub fn pause(&self, point: &str, id: &str) -> Result<(), CoordinatorError> {
        let held_path = self
            .root
            .parent()
            .ok_or(CoordinatorError::Invalid)?
            .join("held-file");
        let mut held = if held_path.exists() {
            Some(
                OpenOptions::new()
                    .append(true)
                    .open(held_path)
                    .map_err(|_| CoordinatorError::Unavailable)?,
            )
        } else {
            None
        };
        self.report(
            "fault.json",
            &json!({"point":point,"operation_id":id,"pid":std::process::id()}),
        )?;
        // The parent observes real durable state, then SIGKILLs this process.
        // No unwinding or synthetic Interrupted return substitutes for a crash.
        loop {
            if self.root.join("release-stale").is_file() {
                if let Some(file) = &mut held {
                    file.write_all(b"stale-write")
                        .and_then(|_| file.sync_all())
                        .map_err(|_| CoordinatorError::Unavailable)?;
                }
                return Err(CoordinatorError::Interrupted);
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    }
}
pub struct StorageFault {
    pub evidence: std::sync::Arc<Evidence>,
    pub point: openmis_coordination::storage_participant::StoragePoint,
}
impl openmis_coordination::storage_participant::StorageObserver for StorageFault {
    fn reached(
        &self,
        point: openmis_coordination::storage_participant::StoragePoint,
    ) -> Result<(), openmis_coordination::storage_participant::StorageError> {
        use openmis_coordination::storage_participant::{StorageError, StoragePoint};
        if point != self.point {
            return Ok(());
        }
        let id = self
            .evidence
            .lock
            .lock()
            .map_err(|_| StorageError::Unavailable)?
            .clone()
            .ok_or(StorageError::Invalid)?;
        let name = match point {
            StoragePoint::BeforeImageMoved => "storage-before-image-moved",
            StoragePoint::AfterImagePublished => "storage-after-image-published",
            _ => return Err(StorageError::Invalid),
        };
        self.evidence
            .event(name, Some(&id), Some("storage-main"))
            .map_err(|_| StorageError::Unavailable)?;
        self.evidence
            .pause(name, &id)
            .map_err(|_| StorageError::Unavailable)
    }
}
pub struct Observer {
    pub evidence: std::sync::Arc<Evidence>,
    pub fault: Option<String>,
}
impl CoordinatorObserver for Observer {
    fn reached(&self, event: &CoordinatorEvent<'_>) -> Result<(), CoordinatorError> {
        let kind = match event.point {
            CoordinatorPoint::IntentDurable => "intent-durable",
            CoordinatorPoint::BeforeParticipantPrepare => "before-participant-prepare",
            CoordinatorPoint::ParticipantPrepared => "participant-prepared",
            CoordinatorPoint::BeforeDecision => "before-decision",
            CoordinatorPoint::DecisionCommitted => "decision-committed",
            CoordinatorPoint::ParticipantResolved => "participant-resolved",
            CoordinatorPoint::AllParticipantsResolved => "all-participants-resolved",
        };
        self.evidence
            .event(kind, Some(event.operation_id), event.resource)?;
        let matched = match self.fault.as_deref() {
            Some("before-prepare") => event.point == CoordinatorPoint::IntentDurable,
            Some("after-first-prepare") => {
                event.point == CoordinatorPoint::ParticipantPrepared
                    && event.resource == Some("postgres-A")
            }
            Some("after-all-prepares" | "cancel-before-decision") => {
                event.point == CoordinatorPoint::BeforeDecision
            }
            Some(
                "after-decision"
                | "cancel-after-decision"
                | "stale-live-owner"
                | "database-fence-denied"
                | "storage-fence-denied"
                | "participant-inaccessible"
                | "ambiguous-prepared-resolution",
            ) => event.point == CoordinatorPoint::DecisionCommitted,
            Some("after-first-resolution" | "partial-publication-readers") => {
                event.point == CoordinatorPoint::ParticipantResolved
                    && event.resource == Some("postgres-A")
            }
            Some("after-database-resolutions") => {
                event.point == CoordinatorPoint::ParticipantResolved
                    && event.resource == Some("postgres-B")
            }
            Some("after-file-publication") => {
                event.point == CoordinatorPoint::ParticipantResolved
                    && event.resource == Some("storage-main")
            }
            _ => false,
        };
        if matched {
            self.evidence.pause(kind, event.operation_id)?;
        }
        Ok(())
    }
}
