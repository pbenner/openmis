//! Real startup, fresh control installation and authenticated catalog browsing.
//! Native schema/privilege provisioning is restricted to this disposable copy.
#[path = "model_activation/fixture.rs"]
#[allow(
    dead_code,
    reason = "Shared isolated fixture includes activation helpers."
)]
mod fixture;
#[path = "../../../tests/contracts/oidc_fixture.rs"]
#[allow(dead_code, reason = "Only provider discovery is needed for startup.")]
mod oidc_fixture;
#[path = "catalog_distribution/startup.rs"]
mod startup;
use openmis_server::{
    catalog::{CatalogMode, load_distribution},
    config::ProcessRole,
};
use serde_json::Value;
use std::{path::PathBuf, time::Duration};

#[tokio::test]
async fn clean_startup_registers_pinned_bam_and_serves_it_without_native_activation() {
    let source = PathBuf::from(
        std::env::var_os("OPENMIS_CATALOG_DISTRIBUTION")
            .expect("Explicit packaged catalog required"),
    );
    assert!(source.is_absolute());
    let f = fixture::fixture().await;
    let before = f.revision().await;
    let provider = oidc_fixture::Fixture::start().await;
    let setup = startup::prepare(&f, &provider, &source).await;
    let config = setup.config.clone();
    let server = tokio::spawn(openmis_server::runtime::run(ProcessRole::Serve, config));
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(65))
        .build()
        .unwrap();
    let url = format!("http://{}/api/v1/schema-catalog", setup.config.http.bind);
    let start = std::time::Instant::now();
    loop {
        if server.is_finished() {
            panic!("Server startup failed: {:?}", server.await);
        }
        if client.get(&url).send().await.is_ok() {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "Startup deadline exceeded"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(
        client.get(&url).send().await.unwrap().status(),
        reqwest::StatusCode::UNAUTHORIZED
    );
    let get = |url: String| client.get(url).bearer_auth(&setup.token);
    let capabilities: Value = get(format!(
        "http://{}/api/v1/capabilities",
        setup.config.http.bind
    ))
    .send()
    .await
    .unwrap()
    .error_for_status()
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(capabilities["write_mode"], "read_only");
    assert!(
        capabilities["operations"]
            .as_array()
            .unwrap()
            .contains(&Value::from("list_schema_catalog"))
    );
    assert!(
        !capabilities["operations"]
            .as_array()
            .unwrap()
            .contains(&Value::from("apply_model_preview"))
    );
    let page: Value = get(url.clone())
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        page["items"].as_array().unwrap().len(),
        1,
        "Synthetic provider must be hidden in production reads"
    );
    let entry = &page["items"][0];
    assert_eq!(entry["availability"], "available");
    let id = entry["id"].as_str().unwrap();
    let response = get(format!("{url}/{id}"))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    let detail: Value = response.json().await.unwrap();
    let catalog = load_distribution(&setup.catalog, CatalogMode::Production).unwrap();
    let expected: Value = serde_json::from_str(catalog.releases()[0].document()).unwrap();
    assert_eq!(detail["bundle"], expected);
    let counts = [
        ("entityTypes", 247),
        ("propertyDefinitions", 1447),
        ("propertyAssignments", 4526),
        ("vocabularies", 185),
        ("vocabularyTerms", 5590),
        ("behaviorReferences", 1),
    ];
    for (field, count) in counts {
        assert_eq!(
            detail["bundle"]["definitions"][field]
                .as_array()
                .unwrap()
                .len(),
            count,
            "{field}"
        );
    }
    let revision = f.store.model_read_revision().await.unwrap();
    catalog.install(&f.store).await.unwrap();
    assert_eq!(
        f.store.model_read_revision().await.unwrap(),
        revision,
        "Repeated startup must not republish catalog state"
    );
    assert_eq!(
        f.revision().await,
        before,
        "Catalog startup cannot mutate native definitions"
    );
    let models: Value = get(format!("http://{}/api/v1/models", setup.config.http.bind))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(models["items"].as_array().unwrap().is_empty());
    assert!(
        load_distribution(
            &setup.catalog.join("examples/quality"),
            CatalogMode::Production
        )
        .is_err()
    );
    assert_eq!(
        load_distribution(
            &setup.catalog.join("examples/quality"),
            CatalogMode::Fixture
        )
        .unwrap()
        .releases()
        .len(),
        1
    );
    server.abort();
    let _ = server.await;
    // Corruption is rejected before startup reaches any database registration.
    std::fs::write(setup.catalog.join("bundles/bam-v0-0.20.0.json"), "{}").unwrap();
    assert_eq!(
        openmis_server::runtime::run(ProcessRole::Serve, setup.config).await,
        Err("catalog_distribution_rejected")
    );
    assert_eq!(f.store.model_read_revision().await.unwrap(), revision);
    f.close().await;
}
