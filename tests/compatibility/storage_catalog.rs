use openmis_compatibility::openbis_7_0::storage::{
    AuxiliaryCatalog, AuxiliaryIdentity, AuxiliaryKind, StorageError,
};
use sqlx::{
    ConnectOptions, PgPool,
    postgres::{PgConnectOptions, PgPoolOptions},
};
async fn pool(suffix: &str) -> PgPool {
    PgPoolOptions::new()
        .max_connections(2)
        .connect_with(
            std::env::var(format!("OPENMIS_NATIVE_{suffix}_URL"))
                .expect("Isolated native participant required")
                .parse::<PgConnectOptions>()
                .unwrap()
                .disable_statement_logging(),
        )
        .await
        .unwrap()
}
fn identity(suffix: &str, kind: AuxiliaryKind) -> AuxiliaryIdentity {
    AuxiliaryIdentity {
        kind,
        database: std::env::var(format!("OPENMIS_NATIVE_{suffix}_DATABASE")).unwrap(),
        system_identifier: std::env::var(format!("OPENMIS_NATIVE_{suffix}_SYSTEM_IDENTIFIER"))
            .unwrap(),
    }
}
#[tokio::test]
async fn native_pathinfo_preserves_file_identity_checksums_and_directories() {
    let p = pool("PATHINFO").await;
    let catalog = AuxiliaryCatalog::new(p.clone(), identity("PATHINFO", AuxiliaryKind::PathInfo))
        .await
        .unwrap();
    let (dataset, location): (String, String) =
        sqlx::query_as("SELECT code,location FROM data_sets ORDER BY id LIMIT 1")
            .fetch_one(&p)
            .await
            .unwrap();
    let files = catalog
        .files(&dataset, &location, 1024, 1_048_576)
        .await
        .unwrap();
    assert_eq!(files.len(), 3);
    assert!(files.iter().any(|f| f.path.is_empty() && f.directory));
    let file = files
        .iter()
        .find(|f| f.path == "original/native.bin")
        .unwrap();
    assert_eq!(file.size, Some(25));
    assert_eq!(file.crc32, Some((-118145056_i32) as u32));
    assert!(!file.directory);
    assert_eq!(
        catalog
            .files(&dataset, "wrong-location", 1024, 1_048_576)
            .await
            .unwrap_err(),
        StorageError::IdentityMismatch
    );
    assert_eq!(
        catalog
            .files(&dataset, &location, 1, 1_048_576)
            .await
            .unwrap_err(),
        StorageError::Capacity
    );
    assert_eq!(
        catalog
            .files(&dataset, &location, 1024, 1)
            .await
            .unwrap_err(),
        StorageError::Capacity
    );
    let mut wrong = identity("PATHINFO", AuxiliaryKind::PathInfo);
    wrong.system_identifier = "wrong cluster".into();
    assert!(matches!(
        AuxiliaryCatalog::new(p, wrong).await,
        Err(StorageError::IdentityMismatch)
    ));
}
#[tokio::test]
async fn retained_messages_and_consumers_are_inventory_not_guessed_pending_work() {
    let p = pool("MESSAGES").await;
    let catalog = AuxiliaryCatalog::new(p.clone(), identity("MESSAGES", AuxiliaryKind::Messages))
        .await
        .unwrap();
    let summary = catalog.messages().await.unwrap();
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM messages")
        .fetch_one(&p)
        .await
        .unwrap();
    assert_eq!(summary.total_messages, count as u64);
    assert!(summary.total_messages >= 3);
    assert_eq!(summary.consumer_positions.len(), 0);
    assert_eq!(summary.unconsumed_marker_count, summary.total_messages);
}

#[tokio::test]
async fn dataset_notifications_preserve_native_encoding_and_transactional_rollback() {
    use openmis_compatibility::openbis_7_0::{
        mutations::MutationError, storage::DatasetCreatedNotification,
    };
    let p = pool("MESSAGES").await;
    let before: i64 = sqlx::query_scalar("SELECT count(*) FROM messages")
        .fetch_one(&p)
        .await
        .unwrap();
    let mut tx = p.begin().await.unwrap();
    let mut plan = DatasetCreatedNotification::prepare_in(
        &mut tx,
        identity("MESSAGES", AuxiliaryKind::Messages),
        "OPENMIS_PRIVATE_NOTIFICATION",
    )
    .await
    .unwrap();
    assert_eq!(plan.allocated_ids().len(), 2);
    let mut other = p.begin().await.unwrap();
    assert!(matches!(
        plan.apply_in(&mut other).await,
        Err(MutationError::Changed)
    ));
    other.rollback().await.unwrap();
    plan.apply_in(&mut tx).await.unwrap();
    plan.recheck_in(&mut tx).await.unwrap();
    let row: serde_json::Value =
        sqlx::query_scalar("SELECT to_jsonb(m) FROM messages m WHERE id=$1")
            .bind(plan.id())
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    assert_eq!(row["type"], "openbis.common.dataSetCreated");
    assert_eq!(
        row["description"],
        "Created [OPENMIS_PRIVATE_NOTIFICATION] data sets"
    );
    assert_eq!(
        row["meta_data"],
        serde_json::json!({"dataSetCodes":["java.util.ArrayList",["OPENMIS_PRIVATE_NOTIFICATION"]]})
    );
    assert_eq!(row["process_id"], plan.process_id());
    assert!(row["consumption_timestamp"].is_null());
    assert!(matches!(
        plan.apply_in(&mut tx).await,
        Err(MutationError::Changed)
    ));
    sqlx::query("UPDATE messages SET description='tampered' WHERE id=$1")
        .bind(plan.id())
        .execute(&mut *tx)
        .await
        .unwrap();
    assert!(matches!(
        plan.recheck_in(&mut tx).await,
        Err(MutationError::Changed)
    ));
    tx.rollback().await.unwrap();
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM messages")
            .fetch_one(&p)
            .await
            .unwrap(),
        before
    );
}
