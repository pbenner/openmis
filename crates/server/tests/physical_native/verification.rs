//! Corrupt only fresh isolated test copies. Keep the durable decision and prove
//! recovery refuses to publish each inconsistent participant until restored.
use super::*;
use openmis_coordination::coordinator::{
    Coordinator, CoordinatorError, Execution, ResolvedOperation,
};
use openmis_server::services::transfer_publication::DatasetTransferServices;
pub async fn inconsistent_rows(
    f: &fixture::Fixture,
    aux: &[auxiliary_fixture::Auxiliary],
    coordinator: &Coordinator,
    publisher: &DatasetTransferServices,
    proof: ResolvedOperation,
) -> ResolvedOperation {
    let id = proof.operation_id().to_owned();
    let retained = f
        .store
        .transfer_publication_intent(&id)
        .await
        .unwrap()
        .unwrap();
    let code = retained.verification["entity"]["code"].as_str().unwrap();
    // Discard the earlier proof: each subsequent publication attempt must use
    // a fresh complete verification after the injected fixture-only changes.
    drop(proof);
    for (pool, statement, parameter) in [
        (
            &f.native,
            "UPDATE external_data SET h5ar_folders=NOT h5ar_folders WHERE id=(SELECT id FROM data_all WHERE code=$1)",
            code.to_owned(),
        ),
        (
            &aux[1].pool,
            "UPDATE data_set_files SET checksum_crc32=checksum_crc32 # 1 WHERE dase_id=(SELECT id FROM data_sets WHERE code=$1) AND relative_path='original/payload/root.bin'",
            code.to_owned(),
        ),
    ] {
        assert_eq!(
            sqlx::query(sqlx::AssertSqlSafe(statement))
                .bind(&parameter)
                .execute(pool)
                .await
                .unwrap()
                .rows_affected(),
            1
        );
        assert!(matches!(
            coordinator.resume_decided(&id, publisher).await.unwrap(),
            Execution::Pending {
                error: CoordinatorError::Verification,
                ..
            }
        ));
        assert_eq!(
            f.store
                .transfer_published_resources(&f.actor, &retained.transfer_id)
                .await
                .unwrap(),
            None
        );
        sqlx::query(sqlx::AssertSqlSafe(statement))
            .bind(parameter)
            .execute(pool)
            .await
            .unwrap();
    }
    let message = retained.verification["notification_id"].as_i64().unwrap();
    let original: String = sqlx::query_scalar("SELECT description FROM messages WHERE id=$1")
        .bind(message)
        .fetch_one(&aux[0].pool)
        .await
        .unwrap();
    sqlx::query("UPDATE messages SET description='injected mismatch' WHERE id=$1")
        .bind(message)
        .execute(&aux[0].pool)
        .await
        .unwrap();
    assert!(matches!(
        coordinator.resume_decided(&id, publisher).await.unwrap(),
        Execution::Pending {
            error: CoordinatorError::Verification,
            ..
        }
    ));
    sqlx::query("UPDATE messages SET description=$2 WHERE id=$1")
        .bind(message)
        .bind(original)
        .execute(&aux[0].pool)
        .await
        .unwrap();
    let Execution::Resolved(proof) = coordinator.resume_decided(&id, publisher).await.unwrap()
    else {
        panic!("restored evidence must verify")
    };
    proof
}
