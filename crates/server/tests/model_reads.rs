//! Catalog and activation history reads use actual isolated PostgreSQL state.
#[path = "model_activation/fixture.rs"]
#[allow(
    dead_code,
    reason = "Shared isolated activation fixture also supplies mutation helpers."
)]
mod fixture;
use fixture::*;
use openmis_compatibility::openbis_7_0::records::ReadError;
use openmis_contracts::values::Nullable;
use openmis_coordination::coordinator::Execution;
use openmis_domain::catalog::CatalogRelease;
use openmis_server::{
    review::authority::ReviewMode,
    services::{
        model_reads::{ModelReadServices, ModelReadSettings},
        records::PageRequest,
    },
};
use sha2::{Digest, Sha256};
use std::time::Duration;

fn page(cursor: Option<String>) -> PageRequest {
    PageRequest { limit: 1, cursor }
}
fn token(value: &Nullable<String>) -> String {
    let Nullable::Value(token) = value else {
        panic!("expected next page")
    };
    token.clone()
}

#[tokio::test]
async fn catalog_is_inspectable_offline_and_publication_controls_model_history() {
    let f = fixture().await;
    let reads = ModelReadServices::new(
        f.store.clone(),
        f.access.clone(),
        ReviewMode::Fixture,
        ModelReadSettings {
            deadline: Duration::from_secs(30),
            max_concurrent: 2,
            max_response_bytes: BUDGET,
        },
    )
    .unwrap();
    let first = reads
        .catalog(
            &f.observer,
            PageRequest {
                limit: 1,
                cursor: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(first.value.items.len(), 1);
    assert_eq!(first.value.items[0].id.0, f.baseline.id());
    assert_eq!(first.value.page.next_cursor, Nullable::Null);
    let detail = reads.release(&f.observer, f.baseline.id()).await.unwrap();
    assert_eq!(detail.value.bundle.0.package.id.0, f.bundle.package.id.0);
    assert!(
        reads
            .release("missing-identity", f.baseline.id())
            .await
            .is_err()
    );
    assert!(
        reads
            .models(
                &f.observer,
                PageRequest {
                    limit: 200,
                    cursor: None
                }
            )
            .await
            .unwrap()
            .value
            .items
            .is_empty()
    );
    let (mut manifest, _, _) = fixture::source_fixture::catalog::fixture();
    let mut second = f.bundle.clone();
    second.package.version = "1.0.1".into();
    let document = serde_json::to_string(&second).unwrap();
    manifest.revision = "fixture-catalog-second-version".into();
    manifest.releases[0].version = second.package.version.clone();
    manifest.releases[0].content_digest = format!("{:x}", Sha256::digest(document.as_bytes()));
    let release = CatalogRelease::supplied(
        &manifest,
        &manifest.releases[0],
        &second,
        &manifest.releases[0].content_digest,
    )
    .unwrap();
    f.store
        .install_supplied_catalog(&manifest, &[(&release, &document)])
        .await
        .unwrap();
    let first = reads.catalog(&f.observer, page(None)).await.unwrap();
    let cursor = token(&first.value.page.next_cursor);
    let second = reads
        .catalog(&f.observer, page(Some(cursor.clone())))
        .await
        .unwrap();
    assert_eq!(second.value.items.len(), 1);
    assert_ne!(first.value.items[0].id, second.value.items[0].id);
    assert_eq!(second.value.page.next_cursor, Nullable::Null);
    assert!(matches!(
        reads.catalog(&f.actor, page(Some(cursor.clone()))).await,
        Err(ReadError::Invalid)
    ));
    assert!(matches!(
        reads
            .catalog(
                &f.observer,
                PageRequest {
                    limit: 2,
                    cursor: Some(cursor.clone())
                }
            )
            .await,
        Err(ReadError::Invalid)
    ));
    let preview = f
        .preview(serde_json::json!({"kind":"catalog_release","schema_release_id":f.baseline.id()}))
        .await;
    let services = f.services();
    let coordinator = f.coordinator(None).await;
    let request = f.application(&preview).await;
    let result = services.execute(&coordinator, request).await.unwrap();
    let Execution::Resolved(proof) = result else {
        panic!("expected native commit")
    };
    assert!(
        reads
            .models(
                &f.observer,
                PageRequest {
                    limit: 200,
                    cursor: None
                }
            )
            .await
            .is_err()
    );
    f.publication.publish(proof).await.unwrap();
    assert!(matches!(
        reads.catalog(&f.observer, page(Some(cursor))).await,
        Err(ReadError::StaleCursor)
    ));
    let models = reads
        .models(
            &f.observer,
            PageRequest {
                limit: 200,
                cursor: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(models.value.items.len(), 1);
    let id = &models.value.items[0].id.0;
    assert_eq!(
        reads.model(&f.observer, id).await.unwrap().value,
        models.value.items[0]
    );
    let history = reads
        .applications(
            &f.observer,
            Some(id),
            PageRequest {
                limit: 1,
                cursor: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(history.value.items.len(), 1);
    assert_eq!(&history.value.items[0].model_id.0, id);
    assert_eq!(
        reads
            .bundle(&f.observer, id)
            .await
            .unwrap()
            .value
            .0
            .package
            .id
            .0,
        f.bundle.package.id.0
    );
    let preview = f
        .preview(serde_json::json!({"kind":"catalog_release","schema_release_id":f.baseline.id()}))
        .await;
    let request = f.application(&preview).await;
    let Execution::Resolved(proof) = services.execute(&coordinator, request).await.unwrap() else {
        panic!("expected no-op activation")
    };
    f.publication.publish(proof).await.unwrap();
    let first = reads
        .applications(&f.observer, Some(id), page(None))
        .await
        .unwrap();
    let cursor = token(&first.value.page.next_cursor);
    let second = reads
        .applications(&f.observer, Some(id), page(Some(cursor.clone())))
        .await
        .unwrap();
    assert_ne!(first.value.items[0].id, second.value.items[0].id);
    assert_eq!(second.value.page.next_cursor, Nullable::Null);
    assert!(matches!(
        reads
            .applications(&f.observer, None, page(Some(cursor)))
            .await,
        Err(ReadError::Invalid)
    ));
    let production = ModelReadServices::new(
        f.store.clone(),
        f.access.clone(),
        ReviewMode::Production,
        ModelReadSettings {
            deadline: Duration::from_secs(30),
            max_concurrent: 2,
            max_response_bytes: BUDGET,
        },
    )
    .unwrap();
    assert!(
        production
            .catalog(
                &f.actor,
                PageRequest {
                    limit: 200,
                    cursor: None
                }
            )
            .await
            .unwrap()
            .value
            .items
            .is_empty()
    );
    assert!(production.release(&f.actor, f.baseline.id()).await.is_err());
    f.close().await;
}
