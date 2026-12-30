//! Full pinned BAM content is inspectable without native activation or a source
//! connection. This fixture establishes no maintainer approval for an extension.
#[path = "model_activation/fixture.rs"]
#[allow(
    dead_code,
    reason = "Shared isolated fixture includes activation helpers."
)]
mod fixture;
use openmis_server::{
    catalog::{CatalogMode, install_supplied},
    review::authority::ReviewMode,
    services::{
        model_reads::{ModelReadServices, ModelReadSettings},
        records::PageRequest,
    },
};
use serde_json::Value;
use std::time::Duration;
#[path = "bam_catalog_fixture/support.rs"]
mod bam_catalog_fixture;

#[tokio::test]
async fn full_bam_catalog_preserves_all_prepared_definitions_without_activation() {
    let (path, bundle, manifest) = bam_catalog_fixture::prepared();
    let f = fixture::fixture().await;
    let before = f.revision().await;
    let releases = install_supplied(
        &f.store,
        path.parent().unwrap(),
        &manifest,
        CatalogMode::Fixture,
    )
    .await
    .unwrap();
    let reads = ModelReadServices::new(
        f.store.clone(),
        f.access.clone(),
        ReviewMode::Fixture,
        ModelReadSettings {
            deadline: Duration::from_secs(60),
            max_concurrent: 1,
            max_response_bytes: fixture::BUDGET,
        },
    )
    .unwrap();
    let page = reads
        .catalog(
            &f.observer,
            PageRequest {
                limit: 200,
                cursor: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(page.value.items.len(), 2);
    assert!(
        page.json.len() < 16 * 1024,
        "Catalog listing must not contain large artifacts"
    );
    let bounded = ModelReadServices::new(
        f.store.clone(),
        f.access.clone(),
        ReviewMode::Fixture,
        ModelReadSettings {
            deadline: Duration::from_secs(30),
            max_concurrent: 1,
            max_response_bytes: 16 * 1024,
        },
    )
    .unwrap();
    assert!(matches!(
        bounded.release(&f.observer, releases[0].id()).await,
        Err(openmis_compatibility::openbis_7_0::records::ReadError::Capacity)
    ));
    let view = reads.release(&f.observer, releases[0].id()).await.unwrap();
    let actual: Value = serde_json::from_str(&view.json).unwrap();
    assert_eq!(actual["bundle"], bundle);
    assert_eq!(actual["entry"]["availability"], "available");
    assert_eq!(
        actual["entry"]["required_capabilities"],
        bundle["requiredCapabilities"]
    );
    assert_eq!(f.revision().await, before);
    assert!(
        f.store
            .model_scope(releases[0].package_id(), releases[0].generation())
            .await
            .unwrap()
            .revision
            .is_none()
    );
    f.close().await;
}
