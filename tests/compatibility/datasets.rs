use openmis_compatibility::openbis_7_0::datasets::dataset_in;
use openmis_domain::entities::dataset::{ArchivingStatus, Completeness, Storage};
use serde_json::Value;
use sqlx::{
    ConnectOptions, PgPool, Row,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::str::FromStr;
async fn pool() -> PgPool {
    let url = std::env::var("OPENMIS_LEGACY_REJECTION_TEST_URL")
        .expect("Explicit isolated native fixture required");
    PgPoolOptions::new()
        .max_connections(1)
        .connect_with(
            PgConnectOptions::from_str(&url)
                .unwrap()
                .disable_statement_logging(),
        )
        .await
        .unwrap()
}
#[tokio::test]
async fn physical_linked_container_and_afs_metadata_preserve_native_identity() {
    let seed: Value = serde_json::from_slice(
        &std::fs::read(std::env::var("OPENMIS_NATIVE_OBSERVATIONS").unwrap()).unwrap(),
    )
    .unwrap();
    let pool = pool().await;
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
        .execute(&mut *tx)
        .await
        .unwrap();
    let rows=sqlx::query("SELECT d.id,d.code,d.data_set_kind,d.afs_data,d.is_valid,ds.uuid,ds.code AS store,s.perm_id AS object,e.perm_id AS collection FROM data_all d JOIN data_stores ds ON ds.id=d.dast_id LEFT JOIN samples_all s ON s.id=d.samp_id LEFT JOIN experiments_all e ON e.id=d.expe_id ORDER BY d.id").fetch_all(&mut *tx).await.unwrap();
    assert!(rows.len() >= 4);
    for row in rows {
        let mapped = dataset_in(&mut tx, row.get("code")).await.unwrap().unwrap();
        assert_eq!(mapped.technical_id, row.get::<i64, _>("id"));
        assert_eq!(mapped.entity.id, row.get::<String, _>("code"));
        assert_eq!(mapped.entity.data_store.uuid, row.get::<String, _>("uuid"));
        assert_eq!(mapped.entity.data_store.code, row.get::<String, _>("store"));
        assert_eq!(
            mapped.entity.owner.object,
            row.get::<Option<String>, _>("object")
        );
        assert_eq!(
            mapped.entity.owner.collection,
            row.get::<Option<String>, _>("collection")
        );
        assert_eq!(mapped.entity.afs_data, row.get::<bool, _>("afs_data"));
        assert_eq!(
            mapped.entity.native_valid,
            row.get::<Option<bool>, _>("is_valid")
        );
        match (&mapped.entity.storage, row.get::<&str, _>("data_set_kind")) {
            (Storage::Physical(storage), "PHYSICAL") => {
                let expected = sqlx::query(
                    "SELECT location,share_id,size,status FROM external_data WHERE id=$1",
                )
                .bind(mapped.technical_id)
                .fetch_one(&mut *tx)
                .await
                .unwrap();
                assert_eq!(storage.location, expected.get::<String, _>("location"));
                assert_eq!(
                    storage.share_id,
                    expected.get::<Option<String>, _>("share_id")
                );
                assert_eq!(storage.size, expected.get::<Option<i64>, _>("size"));
                assert_eq!(storage.status, ArchivingStatus::Available);
                assert_eq!(storage.complete, Completeness::Unknown);
            }
            (Storage::Linked(copies), "LINK") => {
                assert_eq!(copies.len(), 1);
                let native = &seed["cases"]["dss_files"]["dataset_kinds"][&mapped.entity.id]["linkedData"]
                    ["contentCopies"][0];
                assert_eq!(copies[0].id, native["id"]["permId"]);
                assert_eq!(
                    copies[0].external_code.as_deref(),
                    native["externalCode"].as_str()
                );
                assert_eq!(copies[0].path.as_deref(), native["path"].as_str());
                assert_eq!(copies[0].address, "https://example.invalid/reference/");
            }
            (Storage::Container, "CONTAINER") => {}
            _ => panic!("Native dataset kind mismatch"),
        }
        if !mapped.entity.afs_data {
            assert_eq!(
                seed["cases"]["dss_files"]["dataset_kinds"][&mapped.entity.id]["kind"],
                row.get::<&str, _>("data_set_kind")
            );
        }
        sqlx::query("SET LOCAL TIME ZONE 'Asia/Tokyo'")
            .execute(&mut *tx)
            .await
            .unwrap();
        assert_eq!(
            dataset_in(&mut tx, &mapped.entity.id)
                .await
                .unwrap()
                .unwrap(),
            mapped
        );
    }
    assert!(dataset_in(&mut tx, "' OR true --").await.unwrap().is_none());
    tx.rollback().await.unwrap();
    pool.close().await;
}

#[tokio::test]
async fn native_statuses_and_completeness_are_not_guessed_or_conflated_with_file_access() {
    let pool = pool().await;
    let mut tx = pool.begin().await.unwrap();
    let id:String=sqlx::query_scalar("SELECT code FROM data_all WHERE data_set_kind='PHYSICAL' AND NOT afs_data ORDER BY id LIMIT 1").fetch_one(&mut *tx).await.unwrap();
    let original = dataset_in(&mut tx, &id).await.unwrap().unwrap();
    for (native, status) in [
        ("AVAILABLE", ArchivingStatus::Available),
        ("LOCKED", ArchivingStatus::Locked),
        ("ARCHIVED", ArchivingStatus::Archived),
        ("UNARCHIVE_PENDING", ArchivingStatus::UnarchivePending),
        ("ARCHIVE_PENDING", ArchivingStatus::ArchivePending),
        ("BACKUP_PENDING", ArchivingStatus::BackupPending),
    ] {
        sqlx::query("UPDATE external_data SET status=$1 WHERE id=$2")
            .bind(native)
            .bind(original.technical_id)
            .execute(&mut *tx)
            .await
            .unwrap();
        let mapped = dataset_in(&mut tx, &id).await.unwrap().unwrap();
        let Storage::Physical(storage) = mapped.entity.storage else {
            panic!()
        };
        assert_eq!(storage.status, status);
    }
    for (native, expected) in [
        ("T", Completeness::Yes),
        ("F", Completeness::No),
        ("U", Completeness::Unknown),
    ] {
        sqlx::query("UPDATE external_data SET is_complete=$1 WHERE id=$2")
            .bind(native)
            .bind(original.technical_id)
            .execute(&mut *tx)
            .await
            .unwrap();
        let mapped = dataset_in(&mut tx, &id).await.unwrap().unwrap();
        let Storage::Physical(storage) = mapped.entity.storage else {
            panic!()
        };
        assert_eq!(storage.complete, expected);
    }
    let rejected = sqlx::query("UPDATE external_data SET status='UNRECOGNIZED' WHERE id=$1")
        .bind(original.technical_id)
        .execute(&mut *tx)
        .await
        .unwrap_err();
    assert_eq!(
        rejected
            .as_database_error()
            .and_then(|error| error.code())
            .as_deref(),
        Some("23514")
    );
    tx.rollback().await.unwrap();
    let mut check = pool.begin().await.unwrap();
    assert_eq!(
        dataset_in(&mut check, &id).await.unwrap().unwrap(),
        original
    );
    check.rollback().await.unwrap();
    pool.close().await;
}
