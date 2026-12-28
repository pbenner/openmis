#[path = "support/isolated.rs"]
mod isolated;
use openmis_coordination::operation::OperationError;
use serde_json::json;
#[tokio::test]
async fn cursors_bind_principal_query_limit_and_expiry_and_are_bounded() {
    let db = isolated::create().await;
    assert!(!db.installation.is_empty());
    let query = json!({"route":"entities","kind":"objects","limit":2});
    let checkpoint = json!({"after":42,"revision":"verified-version"});
    let token = db
        .store
        .save_read_cursor("reader-a", &query, &checkpoint)
        .await
        .unwrap();
    assert_eq!(token.len(), 36);
    assert_eq!(
        db.store
            .save_read_cursor("reader-a", &query, &checkpoint)
            .await
            .unwrap(),
        token
    );
    assert_eq!(
        db.store
            .resolve_read_cursor("reader-a", &query, &token)
            .await
            .unwrap(),
        checkpoint
    );
    assert_eq!(
        db.store
            .resolve_read_cursor("reader-b", &query, &token)
            .await
            .unwrap_err(),
        OperationError::Invalid
    );
    let mut changed = query.clone();
    changed["limit"] = json!(3);
    assert_eq!(
        db.store
            .resolve_read_cursor("reader-a", &changed, &token)
            .await
            .unwrap_err(),
        OperationError::Invalid
    );
    assert_eq!(
        db.store
            .resolve_read_cursor("reader-a", &query, "invalid")
            .await
            .unwrap_err(),
        OperationError::Invalid
    );
    sqlx::query(
        "UPDATE openmis_control.read_cursor SET expires_at=clock_timestamp()-interval '1 second'",
    )
    .execute(&db.admin)
    .await
    .unwrap();
    assert_eq!(
        db.store
            .resolve_read_cursor("reader-a", &query, &token)
            .await
            .unwrap_err(),
        OperationError::Invalid
    );
    sqlx::query("INSERT INTO openmis_control.read_cursor(principal,query,checkpoint) SELECT 'reader-a','{}','{}' FROM generate_series(1,256)").execute(&db.admin).await.unwrap();
    assert_eq!(
        db.store
            .save_read_cursor("reader-a", &query, &checkpoint)
            .await
            .unwrap_err(),
        OperationError::Capacity
    );
    assert!(
        db.store
            .save_read_cursor("reader-b", &query, &checkpoint)
            .await
            .is_ok()
    );
}
