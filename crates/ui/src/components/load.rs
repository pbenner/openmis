//! Bounded page reads discard superseded and former-session responses.
use crate::{app::Context, transport::UiError};
use leptos::{prelude::*, task::spawn_local};
use std::{
    future::Future,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};
#[derive(Clone)]
pub struct Load<T: Send + Sync + 'static> {
    pub data: RwSignal<Option<Result<Arc<T>, UiError>>>,
    serial: Arc<AtomicU64>,
}
impl<T: Send + Sync + 'static> Default for Load<T> {
    fn default() -> Self {
        Self::new()
    }
}
impl<T: Send + Sync + 'static> Load<T> {
    pub fn replace(&self, result: Result<T, UiError>) {
        self.serial.fetch_add(1, Ordering::SeqCst);
        self.data.set(Some(result.map(Arc::new)));
    }
    pub fn new() -> Self {
        let serial = Arc::new(AtomicU64::new(0));
        let stopped = serial.clone();
        on_cleanup(move || {
            stopped.fetch_add(1, Ordering::SeqCst);
        });
        Self {
            data: RwSignal::new(None),
            serial,
        }
    }
    pub fn fetch(
        &self,
        context: Context,
        generation: u64,
        work: impl Future<Output = Result<T, UiError>> + 'static,
    ) {
        let token = self.serial.fetch_add(1, Ordering::SeqCst) + 1;
        let serial = self.serial.clone();
        let data = self.data;
        data.set(None);
        spawn_local(async move {
            let result = work.await;
            if !context.current(generation) || serial.load(Ordering::SeqCst) != token {
                return;
            }
            if result.as_ref().is_err_and(UiError::unauthenticated) {
                context.expired();
            } else {
                data.set(Some(result.map(Arc::new)));
            }
        });
    }
}
