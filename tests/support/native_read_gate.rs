use openmis_compatibility::openbis_7_0::records::{ReadBarrier, ReadError};
use std::{
    future::{Future, ready},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    },
};

#[derive(Default)]
pub struct Gate {
    pub entries: AtomicUsize,
    pub finishes: AtomicUsize,
    pub reject_before: AtomicBool,
    pub reject_after: AtomicBool,
    pub generation: AtomicU64,
}
#[derive(Clone)]
pub struct Barrier(pub Arc<Gate>);
impl ReadBarrier for Barrier {
    type Permit = String;
    fn enter(&self, _: Vec<String>) -> impl Future<Output = Result<String, ReadError>> + Send {
        self.0.entries.fetch_add(1, Ordering::SeqCst);
        ready(if self.0.reject_before.load(Ordering::SeqCst) {
            Err(ReadError::Unavailable)
        } else {
            Ok(format!(
                "fixture-generation-{}",
                self.0.generation.load(Ordering::SeqCst)
            ))
        })
    }
    fn revision<'a>(&self, p: &'a String) -> &'a str {
        p
    }
    fn cursor_revision<'a>(&self, p: &'a String) -> &'a str {
        p
    }
    fn record_revision(&self, p: &String, _: &[String]) -> Result<String, ReadError> {
        Ok(p.clone())
    }
    fn finish(&self, _: String) -> impl Future<Output = Result<(), ReadError>> + Send {
        self.0.finishes.fetch_add(1, Ordering::SeqCst);
        ready(if self.0.reject_after.load(Ordering::SeqCst) {
            Err(ReadError::Unavailable)
        } else {
            Ok(())
        })
    }
}
