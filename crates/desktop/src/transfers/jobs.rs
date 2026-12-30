//! Bounded status snapshots. File data and native paths never enter these replies.
use crate::Error;
use openmis_contracts::dto;
use openmis_ui::transfers::staging::{Failure, Progress};
use serde::Serialize;
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
#[derive(Clone, Serialize)]
pub struct Snapshot {
    pub state: &'static str,
    pub phase: String,
    pub path: String,
    pub done: String,
    pub total: String,
    /// Largest owned file-payload Vec capacity observed by this staging job.
    pub peak_payload_buffer_bytes: String,
    pub result: Option<dto::FinalizeTransferRequest>,
    pub error: Option<String>,
    pub unauthenticated: bool,
}
pub struct Job {
    cancelled: AtomicBool,
    snapshot: Mutex<Snapshot>,
    updated: Mutex<Instant>,
}
impl Job {
    fn new() -> Self {
        Self {
            cancelled: AtomicBool::new(false),
            snapshot: Mutex::new(Snapshot {
                state: "running",
                phase: "Starting local work".into(),
                path: String::new(),
                done: "0".into(),
                total: "0".into(),
                peak_payload_buffer_bytes: "0".into(),
                result: None,
                error: None,
                unauthenticated: false,
            }),
            updated: Mutex::new(Instant::now() - Duration::from_secs(1)),
        }
    }
    pub fn active(&self) -> bool {
        !self.cancelled.load(Ordering::SeqCst)
    }
    pub fn observe_payload_buffer(&self, capacity: usize) {
        if let Ok(mut snapshot) = self.snapshot.lock() {
            let previous = snapshot
                .peak_payload_buffer_bytes
                .parse::<usize>()
                .unwrap_or(0);
            snapshot.peak_payload_buffer_bytes = previous.max(capacity).to_string();
        }
    }
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }
    pub fn progress(&self, p: Progress) {
        let Ok(mut updated) = self.updated.lock() else {
            return;
        };
        if updated.elapsed() < Duration::from_millis(100) && p.done != p.total {
            return;
        }
        *updated = Instant::now();
        if let Ok(mut s) = self.snapshot.lock() {
            s.phase = p.phase.into();
            s.path = p.path;
            s.done = p.done.to_string();
            s.total = p.total.to_string();
        }
    }
    pub fn finish(&self, result: Result<dto::FinalizeTransferRequest, Failure>) {
        if let Ok(mut s) = self.snapshot.lock() {
            match result {
                Ok(result) if self.active() => {
                    s.state = "completed";
                    s.result = Some(result);
                }
                Ok(_) | Err(Failure::Paused) => s.state = "cancelled",
                Err(error) => {
                    s.state = "failed";
                    s.unauthenticated =
                        matches!(&error,Failure::Transport(e) if e.unauthenticated());
                    s.error = Some(error.message().chars().take(4096).collect());
                }
            }
        }
    }
}
#[derive(Default)]
pub struct Jobs {
    entries: Mutex<BTreeMap<String, Arc<Job>>>,
}
impl Jobs {
    pub fn begin(&self) -> Result<(String, Arc<Job>), Error> {
        let mut entries = self.entries.lock().map_err(|_| Error::Configuration)?;
        // One active upload per profile keeps selections and resume passes exclusive.
        if entries.len() >= 32
            || entries
                .values()
                .any(|j| j.snapshot.lock().is_ok_and(|s| s.state == "running"))
        {
            return Err(Error::Capacity);
        }
        let id = uuid::Uuid::new_v4().to_string();
        let job = Arc::new(Job::new());
        entries.insert(id.clone(), job.clone());
        Ok((id, job))
    }
    pub fn snapshot(&self, id: &str) -> Result<Snapshot, Error> {
        let entries = self.entries.lock().map_err(|_| Error::Configuration)?;
        let job = entries.get(id).ok_or(Error::Forbidden)?;
        Ok(job
            .snapshot
            .lock()
            .map_err(|_| Error::Configuration)?
            .clone())
    }
    pub fn cancel(&self, id: &str) -> Result<(), Error> {
        self.entries
            .lock()
            .map_err(|_| Error::Configuration)?
            .get(id)
            .ok_or(Error::Forbidden)?
            .cancel();
        Ok(())
    }
    pub fn forget(&self, id: &str) -> Result<(), Error> {
        let mut entries = self.entries.lock().map_err(|_| Error::Configuration)?;
        let job = entries.get(id).ok_or(Error::Forbidden)?;
        if job.snapshot.lock().map_err(|_| Error::Configuration)?.state == "running" {
            return Err(Error::Capacity);
        }
        entries.remove(id);
        Ok(())
    }
    pub fn cancel_all(&self) {
        if let Ok(jobs) = self.entries.lock() {
            for job in jobs.values() {
                job.cancel();
            }
        }
    }
}
