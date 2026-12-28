use openmis_compatibility::openbis_7_0::mutations::identifiers::{
    NativeSequence, format_perm_id, preview_sequence_in,
};
use serde_json::Value;
use sqlx::{
    ConnectOptions,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::str::FromStr;
static ALLOCATION: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[test]
fn permanent_id_format_matches_the_bundled_dao_with_explicit_utc_inputs() {
    let rows: Value = serde_json::from_str(include_str!(
        "../../fixtures/openbis-7.0.0/identifier-observations.json"
    ))
    .unwrap();
    assert_eq!(rows.as_array().unwrap().len(), 8);
    for row in rows.as_array().unwrap() {
        assert_eq!(row["accepted"], true);
        assert_eq!(
            row["native_queries"],
            serde_json::json!(["select nextval('PERM_ID_SEQ')"])
        );
        assert_eq!(
            format_perm_id(
                row["epoch_millis"].as_i64().unwrap(),
                row["sequence"].as_i64().unwrap()
            )
            .unwrap(),
            row["normalized"]
        );
    }
    assert!(format_perm_id(-1, 1).is_err());
    assert!(format_perm_id(0, 0).is_err());
    assert!(format_perm_id(0, -1).is_err());
}

#[tokio::test]
async fn preview_does_not_consume_and_actual_allocation_matches_the_locked_preview() {
    let _serial = ALLOCATION.lock().await;
    let options = PgConnectOptions::from_str(
        &std::env::var("OPENMIS_LEGACY_REJECTION_TEST_URL")
            .expect("Explicit isolated native fixture required"),
    )
    .unwrap()
    .disable_statement_logging();
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    let before: (i64, bool) = sqlx::query_as("SELECT last_value,is_called FROM perm_id_seq")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    let preview = preview_sequence_in(&mut tx, NativeSequence::PermId, 2)
        .await
        .unwrap();
    let unchanged: (i64, bool) = sqlx::query_as("SELECT last_value,is_called FROM perm_id_seq")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(
        unchanged, before,
        "Pre-intent allocation preview must have no sequence effect"
    );
    let ids = preview.values().to_vec();
    assert_eq!(ids.len(), 2);
    assert_eq!(ids[0], if before.1 { before.0 + 1 } else { before.0 });
    assert_eq!(ids[1], ids[0] + 1);
    // This isolated allocator test deliberately advances the native sequence.
    // No entity is inserted. Production consumption belongs after durable intent.
    preview.consume_in(&mut tx).await.unwrap();
    let after: i64 = sqlx::query_scalar("SELECT last_value FROM perm_id_seq")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(after, ids[1]);
    tx.rollback().await.unwrap();
    pool.close().await;
}

#[tokio::test]
async fn allocation_contention_returns_without_waiting_inside_control_admission() {
    let _serial = ALLOCATION.lock().await;
    let options =
        PgConnectOptions::from_str(&std::env::var("OPENMIS_LEGACY_REJECTION_TEST_URL").unwrap())
            .unwrap()
            .disable_statement_logging();
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect_with(options)
        .await
        .unwrap();
    let mut first = pool.begin().await.unwrap();
    let mut second = pool.begin().await.unwrap();
    let _held = preview_sequence_in(&mut first, NativeSequence::PermId, 1)
        .await
        .unwrap();
    let attempt = tokio::time::timeout(
        std::time::Duration::from_millis(250),
        preview_sequence_in(&mut second, NativeSequence::PermId, 1),
    )
    .await;
    assert!(
        matches!(attempt, Ok(Err(_))),
        "Native admission must fail promptly on contention, not wait while holding the control lock"
    );
    second.rollback().await.unwrap();
    first.rollback().await.unwrap();
    pool.close().await;
}

#[tokio::test]
async fn allocation_preview_cannot_outlive_its_native_transaction() {
    let _serial = ALLOCATION.lock().await;
    let options =
        PgConnectOptions::from_str(&std::env::var("OPENMIS_LEGACY_REJECTION_TEST_URL").unwrap())
            .unwrap()
            .disable_statement_logging();
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    let preview = preview_sequence_in(&mut tx, NativeSequence::PermId, 1)
        .await
        .unwrap();
    tx.rollback().await.unwrap();
    let before: i64 = sqlx::query_scalar("SELECT last_value FROM perm_id_seq")
        .fetch_one(&pool)
        .await
        .unwrap();
    let mut other = pool.begin().await.unwrap();
    assert!(
        preview.consume_in(&mut other).await.is_err(),
        "A preview must retain the transaction and its allocation lock"
    );
    other.rollback().await.unwrap();
    let after: i64 = sqlx::query_scalar("SELECT last_value FROM perm_id_seq")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(before, after);
    pool.close().await;
}

#[tokio::test]
async fn rolling_back_the_lock_savepoint_invalidates_the_allocation_preview() {
    let _serial = ALLOCATION.lock().await;
    let options =
        PgConnectOptions::from_str(&std::env::var("OPENMIS_LEGACY_REJECTION_TEST_URL").unwrap())
            .unwrap()
            .disable_statement_logging();
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SAVEPOINT allocation_scope")
        .execute(&mut *tx)
        .await
        .unwrap();
    let preview = preview_sequence_in(&mut tx, NativeSequence::PermId, 1)
        .await
        .unwrap();
    sqlx::query("ROLLBACK TO SAVEPOINT allocation_scope")
        .execute(&mut *tx)
        .await
        .unwrap();
    let before: i64 = sqlx::query_scalar("SELECT last_value FROM perm_id_seq")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert!(
        preview.consume_in(&mut tx).await.is_err(),
        "A live transaction is insufficient after its allocation lock was released"
    );
    let after: i64 = sqlx::query_scalar("SELECT last_value FROM perm_id_seq")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(before, after);
    tx.rollback().await.unwrap();
    pool.close().await;
}
