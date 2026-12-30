use super::*;
use openmis_compatibility::openbis_7_0::storage::{
    AuxiliaryKind, PathinfoEntry, PathinfoRegistration,
};

fn entries() -> Vec<PathinfoEntry> {
    let report: Value = serde_json::from_str(include_str!(
        "../../../../fixtures/files/openbis-7.0.0-physical-uploads.json"
    ))
    .unwrap();
    let case = &report["cases"]["bound_object"];
    case["filesystem"]
        .as_array()
        .unwrap()
        .iter()
        .map(|file| {
            let row = case["catalog"]["pathinfo_files"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["relative_path"] == file["path"])
                .unwrap();
            PathinfoEntry {
                path: file["path"].as_str().unwrap().into(),
                directory: file["directory"].as_bool().unwrap(),
                size_bytes: row["size_in_bytes"].as_u64().unwrap(),
                modified_unix_millis: file["modified_epoch_ms"].as_i64().unwrap(),
                crc32: row["checksum_crc32"].as_i64().map(|v| v as i32),
            }
        })
        .collect()
}
#[tokio::test]
async fn pathinfo_registration_matches_native_tree_and_checks_complete_results() {
    let mut auxiliary = auxiliary_fixture::auxiliary().await;
    let f = auxiliary
        .iter_mut()
        .find(|a| a.identity.kind == AuxiliaryKind::PathInfo)
        .unwrap();
    let mut tx = f.pool.begin().await.unwrap();
    let code = "OPENMIS_PATHINFO_UPLOAD";
    let location = "fixture-store/ab/cd/ef/OPENMIS_PATHINFO_UPLOAD";
    let expected = entries();
    let mut plan = PathinfoRegistration::prepare_in(
        &mut tx,
        f.identity.clone(),
        code,
        location,
        expected.clone(),
    )
    .await
    .unwrap();
    assert_eq!(plan.files().len(), 9);
    assert_eq!(plan.allocated_ids().len(), 10);
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM data_sets WHERE code=$1")
            .bind(code)
            .fetch_one(&mut *tx)
            .await
            .unwrap(),
        0
    );
    let mut other = f.pool.begin().await.unwrap();
    assert_eq!(plan.apply_in(&mut other).await, Err(MutationError::Changed));
    other.rollback().await.unwrap();
    plan.apply_in(&mut tx).await.unwrap();
    plan.recheck_in(&mut tx).await.unwrap();
    assert_eq!(plan.apply_in(&mut tx).await, Err(MutationError::Changed));
    tx.commit().await.unwrap();
    let mut read = f.pool.begin().await.unwrap();
    assert!(
        PathinfoRegistration::verify_in(
            &mut read,
            &f.identity,
            plan.dataset_id(),
            code,
            location,
            plan.files(),
            true
        )
        .await
        .unwrap()
    );
    assert!(
        !PathinfoRegistration::verify_in(
            &mut read,
            &f.identity,
            plan.dataset_id(),
            code,
            location,
            plan.files(),
            false
        )
        .await
        .unwrap()
    );
    sqlx::query("UPDATE data_set_files SET checksum_crc32=1 WHERE dase_id=$1 AND NOT is_directory")
        .bind(plan.dataset_id())
        .execute(&mut *read)
        .await
        .unwrap();
    assert!(
        !PathinfoRegistration::verify_in(
            &mut read,
            &f.identity,
            plan.dataset_id(),
            code,
            location,
            plan.files(),
            true
        )
        .await
        .unwrap()
    );
    read.rollback().await.unwrap();
    let mut tx = f.pool.begin().await.unwrap();
    let mut aborted = PathinfoRegistration::prepare_in(
        &mut tx,
        f.identity.clone(),
        "ABORTED_UPLOAD",
        "fixture-store/aa/bb/cc/ABORTED_UPLOAD",
        expected,
    )
    .await
    .unwrap();
    aborted.apply_in(&mut tx).await.unwrap();
    aborted.recheck_in(&mut tx).await.unwrap();
    tx.rollback().await.unwrap();
    assert!(
        PathinfoRegistration::verify_in(
            &mut f.pool.acquire().await.unwrap(),
            &f.identity,
            aborted.dataset_id(),
            "ABORTED_UPLOAD",
            "fixture-store/aa/bb/cc/ABORTED_UPLOAD",
            aborted.files(),
            false
        )
        .await
        .unwrap()
    );
}

#[tokio::test]
async fn pathinfo_rejects_incomplete_or_inconsistent_tree_metadata_before_writes() {
    let mut auxiliary = auxiliary_fixture::auxiliary().await;
    let f = auxiliary
        .iter_mut()
        .find(|a| a.identity.kind == AuxiliaryKind::PathInfo)
        .unwrap();
    for mode in ["root", "parent", "duplicate", "crc", "size", "length"] {
        let mut rows = entries();
        match mode {
            "root" => rows.retain(|e| !e.path.is_empty()),
            "parent" => rows.retain(|e| e.path != "original/payload/nested ü"),
            "duplicate" => rows.push(rows.last().unwrap().clone()),
            "crc" => rows.iter_mut().find(|e| e.directory).unwrap().crc32 = Some(0),
            "size" => {
                rows.iter_mut()
                    .find(|e| e.path.is_empty())
                    .unwrap()
                    .size_bytes = 1
            }
            _ => {
                rows.last_mut().unwrap().path = std::iter::repeat_n("x".repeat(220), 5)
                    .collect::<Vec<_>>()
                    .join("/")
            }
        }
        let mut tx = f.pool.begin().await.unwrap();
        assert!(
            matches!(
                PathinfoRegistration::prepare_in(
                    &mut tx,
                    f.identity.clone(),
                    "REJECTED",
                    "fixture-store/aa/bb/cc/REJECTED",
                    rows
                )
                .await,
                Err(MutationError::Invalid)
            ),
            "{mode}"
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM data_sets WHERE code='REJECTED'")
                .fetch_one(&mut *tx)
                .await
                .unwrap(),
            0
        );
        tx.rollback().await.unwrap();
    }
}

#[tokio::test]
async fn pathinfo_bounded_batches_preserve_parents_and_all_rows() {
    let mut auxiliary = auxiliary_fixture::auxiliary().await;
    let f = auxiliary
        .iter_mut()
        .find(|a| a.identity.kind == AuxiliaryKind::PathInfo)
        .unwrap();
    let mut entries = vec![PathinfoEntry {
        path: "".into(),
        directory: true,
        size_bytes: 2700,
        modified_unix_millis: 1_798_542_385_691,
        crc32: None,
    }];
    let mut parent = entries[0].clone();
    parent.path = "original".into();
    entries.push(parent);
    for index in 0..300 {
        entries.push(PathinfoEntry {
            path: format!("original/file-{index:04}"),
            directory: false,
            size_bytes: 9,
            modified_unix_millis: 1_798_542_385_691,
            crc32: Some(-873187034),
        });
    }
    let mut tx = f.pool.begin().await.unwrap();
    let mut plan = PathinfoRegistration::prepare_in(
        &mut tx,
        f.identity.clone(),
        "BATCHED_UPLOAD",
        "fixture-store/aa/bb/cc/BATCHED_UPLOAD",
        entries,
    )
    .await
    .unwrap();
    plan.apply_in(&mut tx).await.unwrap();
    plan.recheck_in(&mut tx).await.unwrap();
    assert_eq!(plan.files().len(), 302);
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM data_set_files WHERE dase_id=$1")
            .bind(plan.dataset_id())
            .fetch_one(&mut *tx)
            .await
            .unwrap(),
        302
    );
    tx.rollback().await.unwrap();
}
