//! Observed application payload capacities. Per-stream component maxima are
//! summed conservatively; process RSS and transport/allocator overhead are separate.
use std::sync::{
    Arc,
    atomic::{AtomicU64, AtomicUsize, Ordering},
};

static UPLOAD_INGRESS_PEAK: AtomicUsize = AtomicUsize::new(0);
static UPLOAD_PIPELINE_PEAK: AtomicUsize = AtomicUsize::new(0);
static DOWNLOAD_FRAME_PEAK: AtomicUsize = AtomicUsize::new(0);
static UPLOAD_FRAMES: AtomicU64 = AtomicU64::new(0);
static UPLOAD_PIPELINES: AtomicU64 = AtomicU64::new(0);
static DOWNLOAD_FRAMES: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Default)]
struct Counts {
    current: AtomicUsize,
    peak: AtomicUsize,
    external: AtomicUsize,
}

#[derive(Clone, Debug)]
pub(crate) struct Meter(Arc<Counts>);
#[derive(Debug)]
pub(crate) struct Lease {
    meter: Meter,
    bytes: usize,
}
impl Drop for Lease {
    fn drop(&mut self) {
        self.meter.0.current.fetch_sub(self.bytes, Ordering::SeqCst);
    }
}
impl Meter {
    pub(crate) fn new() -> Self {
        UPLOAD_PIPELINES.fetch_add(1, Ordering::Relaxed);
        Self(Arc::new(Counts::default()))
    }
    pub(crate) fn retain(&self, bytes: usize) -> Lease {
        let current = self.0.current.fetch_add(bytes, Ordering::SeqCst) + bytes;
        self.0.peak.fetch_max(current, Ordering::SeqCst);
        UPLOAD_PIPELINE_PEAK.fetch_max(self.upper_bound(), Ordering::SeqCst);
        Lease {
            meter: self.clone(),
            bytes,
        }
    }
    pub(crate) fn observe_external(&self, bytes: usize) {
        self.0.external.fetch_max(bytes, Ordering::SeqCst);
        UPLOAD_PIPELINE_PEAK.fetch_max(self.upper_bound(), Ordering::SeqCst);
    }
    pub(crate) fn upper_bound(&self) -> usize {
        self.0
            .peak
            .load(Ordering::SeqCst)
            .saturating_add(self.0.external.load(Ordering::SeqCst))
    }
    #[cfg(test)]
    pub(crate) fn current(&self) -> usize {
        self.0.current.load(Ordering::SeqCst)
    }
}
pub(crate) fn upload_frame(bytes: usize) {
    UPLOAD_INGRESS_PEAK.fetch_max(bytes, Ordering::SeqCst);
    UPLOAD_FRAMES.fetch_add(1, Ordering::Relaxed);
}
pub(crate) fn download_frame(frame_capacity: usize, scratch_capacity: usize) {
    DOWNLOAD_FRAME_PEAK.fetch_max(
        frame_capacity.saturating_add(scratch_capacity),
        Ordering::SeqCst,
    );
    DOWNLOAD_FRAMES.fetch_add(1, Ordering::Relaxed);
}

#[derive(Debug, serde::Serialize)]
pub struct Snapshot {
    pub upload_ingress_peak_bytes: usize,
    pub upload_pipeline_peak_bytes: usize,
    pub upload_per_stream_upper_bound_bytes: usize,
    pub download_per_stream_upper_bound_bytes: usize,
    pub observed_upload_frames: u64,
    pub observed_upload_pipelines: u64,
    pub observed_download_allocation_samples: u64,
    pub scope: &'static str,
}
pub fn snapshot() -> Snapshot {
    let ingress = UPLOAD_INGRESS_PEAK.load(Ordering::SeqCst);
    let pipeline = UPLOAD_PIPELINE_PEAK.load(Ordering::SeqCst);
    Snapshot {
        upload_ingress_peak_bytes: ingress,
        upload_pipeline_peak_bytes: pipeline,
        upload_per_stream_upper_bound_bytes: ingress.saturating_add(pipeline),
        download_per_stream_upper_bound_bytes: DOWNLOAD_FRAME_PEAK.load(Ordering::SeqCst),
        observed_upload_frames: UPLOAD_FRAMES.load(Ordering::Relaxed),
        observed_upload_pipelines: UPLOAD_PIPELINES.load(Ordering::Relaxed),
        observed_download_allocation_samples: DOWNLOAD_FRAMES.load(Ordering::Relaxed),
        scope: "application-payload-component-upper-bounds-since-process-start",
    }
}
