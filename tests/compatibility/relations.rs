#[path = "../support/native_read_gate.rs"]
mod support;
use openmis_compatibility::openbis_7_0::{
    access::AccessDirectory,
    records::{ReadError, ReadSettings},
    relations::{Direction, NativeRelationKey, RelationBrowse, RelationReader},
};
use openmis_domain::{
    metadata::definitions::EntityKind,
    relations::{Endpoint, RelationKind},
};
use sqlx::{
    ConnectOptions, PgPool,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::{
    collections::BTreeSet,
    sync::{Arc, atomic::Ordering},
    time::Duration,
};
use support::{Barrier, Gate};

async fn setup() -> (
    PgPool,
    RelationReader<Barrier>,
    Arc<Gate>,
    String,
    Endpoint,
    Endpoint,
) {
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect_with(
            std::env::var("OPENMIS_LEGACY_REJECTION_TEST_URL")
                .expect("Explicit native fixture required")
                .parse::<PgConnectOptions>()
                .unwrap()
                .disable_statement_logging(),
        )
        .await
        .unwrap();
    let access = AccessDirectory::new(pool.clone(), true);
    let actor = access
        .by_name("fixture_admin")
        .await
        .unwrap()
        .unwrap()
        .identity
        .id;
    let observed: serde_json::Value = serde_json::from_slice(
        &std::fs::read(
            std::env::var("OPENMIS_NATIVE_OBSERVATIONS")
                .expect("Explicit native seed observations required"),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(observed["cases"]["relations"]["passed"], true);
    let parent = Endpoint {
        kind: EntityKind::Object,
        id: observed["cases"]["relations"]["parent"]["permId"]
            .as_str()
            .unwrap()
            .into(),
    };
    let child = Endpoint {
        kind: EntityKind::Object,
        id: observed["cases"]["relations"]["child"]["permId"]
            .as_str()
            .unwrap()
            .into(),
    };
    let gate = Arc::new(Gate::default());
    let reader = RelationReader::new(
        pool.clone(),
        access,
        Barrier(gate.clone()),
        ReadSettings {
            max_page_size: 256,
            max_scan: 1024,
            max_native_bytes: 8_388_608,
            deadline: Duration::from_secs(5),
        },
    )
    .unwrap();
    (pool, reader, gate, actor, parent, child)
}
#[tokio::test]
async fn native_relations_keep_semantic_and_provenance_identity_separate() {
    let (_, reader, _, actor, parent, child) = setup().await;
    let page = reader
        .list(&actor, 0, &child, RelationBrowse::first(16))
        .await
        .unwrap();
    assert!(page.next.is_none());
    assert_eq!(
        page.items.len(),
        4,
        "Native seed has one parent edge and three property-reference rows"
    );
    let mut semantic = 0;
    for relation in &page.items {
        NativeRelationKey::parse(&relation.id).unwrap();
        assert_eq!(
            reader.detail(&actor, 0, &relation.id).await.unwrap(),
            *relation
        );
        match relation.edge.kind {
            RelationKind::ParentChild => {
                assert_eq!(relation.edge.source, parent);
                assert_eq!(relation.edge.target, child);
                assert!(relation.edge.property_code.is_none());
            }
            RelationKind::SemanticReference => {
                semantic += 1;
                assert_eq!(relation.edge.source, child);
                assert!(matches!(
                    relation.edge.property_code.as_deref(),
                    Some("OM_FIXTURE_SAMPLE" | "OM_FIXTURE_MULTI_SAMPLE")
                ));
            }
        }
    }
    assert_eq!(semantic, 3);
    let mut browse = RelationBrowse::first(1);
    let mut ids = BTreeSet::new();
    loop {
        let page = reader
            .list(&actor, 0, &child, browse.clone())
            .await
            .unwrap();
        assert_eq!(page.items.len(), 1);
        assert!(ids.insert(page.items[0].id.clone()));
        let Some(next) = page.next else { break };
        browse.after = Some(next);
    }
    assert_eq!(ids.len(), 4);
    let mut browse = RelationBrowse::first(16);
    browse.direction = Direction::Incoming;
    let incoming = reader.list(&actor, 0, &child, browse).await.unwrap();
    assert_eq!(incoming.items.len(), 1);
    assert_eq!(incoming.items[0].edge.kind, RelationKind::ParentChild);
    let mut browse = RelationBrowse::first(16);
    browse.kind = Some(RelationKind::SemanticReference);
    assert_eq!(
        reader
            .list(&actor, 0, &child, browse)
            .await
            .unwrap()
            .items
            .len(),
        3
    );
}
#[tokio::test]
async fn relation_reads_recheck_publication_and_bind_the_cursor() {
    let (_, reader, gate, actor, parent, child) = setup().await;
    let page = reader
        .list(&actor, 0, &child, RelationBrowse::first(1))
        .await
        .unwrap();
    let cursor = page.next.unwrap();
    let mut browse = RelationBrowse::first(1);
    browse.after = Some(cursor);
    assert!(matches!(
        reader.list(&actor, 0, &parent, browse.clone()).await,
        Err(ReadError::Invalid)
    ));
    let mut wrong = browse.clone();
    wrong.direction = Direction::Outgoing;
    assert!(matches!(
        reader.list(&actor, 0, &child, wrong).await,
        Err(ReadError::Invalid)
    ));
    gate.generation.store(1, Ordering::SeqCst);
    assert!(matches!(
        reader.list(&actor, 0, &child, browse).await,
        Err(ReadError::StaleCursor)
    ));
    gate.reject_before.store(true, Ordering::SeqCst);
    let entries = gate.entries.load(Ordering::SeqCst);
    assert!(matches!(
        reader
            .list("9223372036854775807", 0, &child, RelationBrowse::first(2))
            .await,
        Err(ReadError::NotFound)
    ));
    assert_eq!(gate.entries.load(Ordering::SeqCst), entries);
    assert!(matches!(
        reader
            .list(&actor, 0, &child, RelationBrowse::first(2))
            .await,
        Err(ReadError::Unavailable)
    ));
    gate.reject_before.store(false, Ordering::SeqCst);
    gate.reject_after.store(true, Ordering::SeqCst);
    assert!(matches!(
        reader
            .list(&actor, 0, &child, RelationBrowse::first(2))
            .await,
        Err(ReadError::Unavailable)
    ));
}

#[tokio::test]
async fn relation_reads_are_bounded_and_timezone_independent() {
    let (pool, reader, _, actor, _, child) = setup().await;
    let expected = reader
        .list(&actor, 0, &child, RelationBrowse::first(16))
        .await
        .unwrap();
    let options = std::env::var("OPENMIS_LEGACY_REJECTION_TEST_URL")
        .unwrap()
        .parse::<PgConnectOptions>()
        .unwrap()
        .disable_statement_logging();
    let zoned = PgPoolOptions::new()
        .max_connections(2)
        .after_connect(|c, _| {
            Box::pin(async move {
                sqlx::query("SET TIME ZONE 'Pacific/Honolulu'")
                    .execute(c)
                    .await?;
                Ok(())
            })
        })
        .connect_with(options)
        .await
        .unwrap();
    let settings = ReadSettings {
        max_page_size: 256,
        max_scan: 1024,
        max_native_bytes: 8_388_608,
        deadline: Duration::from_secs(5),
    };
    let other = RelationReader::new(
        zoned.clone(),
        AccessDirectory::new(zoned.clone(), true),
        Barrier(Arc::new(Gate::default())),
        settings,
    )
    .unwrap();
    assert_eq!(
        other
            .list(&actor, 0, &child, RelationBrowse::first(16))
            .await
            .unwrap()
            .items,
        expected.items
    );
    for settings in [
        ReadSettings {
            max_page_size: 1,
            max_scan: 1,
            ..settings
        },
        ReadSettings {
            max_native_bytes: 1024,
            ..settings
        },
    ] {
        let bounded = RelationReader::new(
            pool.clone(),
            AccessDirectory::new(pool.clone(), true),
            Barrier(Arc::new(Gate::default())),
            settings,
        )
        .unwrap();
        assert!(matches!(
            bounded
                .list(&actor, 0, &child, RelationBrowse::first(1))
                .await,
            Err(ReadError::Capacity)
        ));
    }
    zoned.close().await;
    pool.close().await;
}
