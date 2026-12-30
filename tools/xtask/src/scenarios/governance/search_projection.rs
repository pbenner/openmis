//! Explicit bounded ticks of the same production worker used by the fixture server.
use super::{
    services::Context,
    settings::{Action, Settings},
};
use openmis_coordination::search::Readiness;
use serde_json::{Value, json};
use std::path::Path;

pub(super) async fn run(settings: &Settings, base: &Path) -> Result<Value, String> {
    let Action::SearchProjection { steps } = settings.action else {
        return Err("Search projection settings required".into());
    };
    if steps > 64 {
        return Err("A bounded number of projection steps is required".into());
    }
    let store = settings.core.store(base).await?;
    if steps > 0 {
        let context = Context::open(&settings.core, base).await?;
        let worker = context.search_worker()?;
        for _ in 0..steps {
            worker
                .tick()
                .await
                .map_err(|_| "Native search projection step failed")?;
        }
    }
    let state = store
        .search_readiness()
        .await
        .map_err(|_| "Search readiness unavailable")?;
    let (status, generation) = match state {
        Readiness::Ready(stamp) => ("ready", Some(stamp.generation)),
        Readiness::Rebuilding => ("rebuilding", None),
        Readiness::Unavailable => ("unavailable", None),
    };
    store.close().await;
    Ok(
        json!({"fixture_only":true,"origin":"rust-production-projection","steps":steps,"status":status,"generation":generation}),
    )
}
