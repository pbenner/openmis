//! Opt-in private fixture observations, sampled from the actual SQLx pools.
use super::services::Context;
use openmis_coordination::control::{ControlStore, PoolSnapshot};
use serde_json::json;
use std::{io::Write, os::unix::fs::OpenOptionsExt, path::Path, time::Duration};

pub(super) fn start(
    path: &Path,
    context: &Context,
    http_store: Option<ControlStore>,
) -> Result<tokio::task::JoinHandle<Result<(), String>>, String> {
    if !path.is_absolute() {
        return Err("An absolute private load metrics file is required".into());
    }
    let mut file = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(path)
        .map_err(|_| "A fresh private load metrics file is required")?;
    let native = context.native.clone();
    let control = context.store.clone();
    Ok(tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(1));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        // A runaway fixture cannot grow this observation log indefinitely.
        for sequence in 0..86_400_u32 {
            interval.tick().await;
            let value = json!({
                "format":"openmis.load-pools/1", "pid":std::process::id(), "sequence":sequence,
                "unix_ms":std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
                    .map_err(|_| "Invalid metrics clock")?.as_millis(),
                "sample_interval_ms":1000, "native":PoolSnapshot {
                    connections:native.size(), idle:native.num_idle(),
                    capacity:native.options().get_max_connections(),
                }, "service_control":control.connection_pool_snapshot(),
                "http_control":http_store.as_ref().map(ControlStore::connection_pool_snapshot),
                "scope":"listed-pools-only", "acquisition_wait_measured":false,
                "payload":openmis_server::services::payload::snapshot(),
            });
            let line = serde_json::to_string(&value).map_err(|_| "Cannot encode load metrics")?;
            writeln!(file, "{line}").map_err(|_| "Cannot persist load metrics")?;
        }
        Err("Fixture load metrics exceeded the one-day budget".into())
    }))
}
