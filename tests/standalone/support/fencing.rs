use super::postgres::Cluster;

pub async fn empty(db: &Cluster) {
    let mut control = db.admin("om_control").await;
    let evidence:(i64,i64,i64,i64)=sqlx::query_as("SELECT epoch,(SELECT count(*) FROM openmis_control.operation),(SELECT count(*) FROM openmis_control.job),(SELECT count(*) FROM pg_prepared_xacts) FROM openmis_control.installation").fetch_one(&mut control).await.unwrap();
    assert_eq!(evidence, (1, 0, 0, 0));
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM openmis_research.space")
            .fetch_one(&mut db.admin("om_data").await)
            .await
            .unwrap(),
        0
    );
}

use openmis_coordination::{
    control::{ControlStore, DatabaseConfig},
    coordinator::Execution,
    fencing::{DatabaseFenceSettings, DatabaseTarget, fence_database},
    jobs::{JobLimits, JobQueue},
    participant::PgRecoverySettings,
    publication::{Publication, ReadLimits},
    recovery::Recovery,
    storage_participant::StorageInventory,
};
use openmis_server::services::standalone::{RESOURCE, SpaceVerifier};
use sqlx::{PgConnection, PgPool};
use std::time::Duration;

pub async fn fence_and_resolve(db: &Cluster, cluster: &str, op: Option<&str>) {
    let store = ControlStore::connect(
        DatabaseConfig::new(
            db.url("om_control", "om_control"),
            "om_control".into(),
            "om_control".into(),
            8,
        )
        .unwrap(),
    )
    .await
    .unwrap();
    let target = DatabaseTarget {
        resource: RESOURCE.into(),
        database: "om_data".into(),
        system_identifier: cluster.into(),
        retired_roles: vec!["om_writer".into()],
        recovery_role: "om_recovery".into(),
    };
    let guard = store
        .begin_standalone_fence(1, target.clone())
        .await
        .unwrap();
    let proof = fence_database(DatabaseFenceSettings {
        resource: target.resource.clone(),
        database_url: db.url("fixture", "om_data"),
        database: target.database.clone(),
        system_identifier: cluster.into(),
        operator_role: "fixture".into(),
        retired_roles: target.retired_roles,
        recovery_role: "om_recovery".into(),
        timeout_seconds: 10,
    })
    .await
    .unwrap();
    let ownership = guard.finish_standalone(proof).await.unwrap();
    assert_eq!(ownership.epoch(), 2);
    let storage = StorageInventory::open(store.clone(), vec![], None)
        .await
        .unwrap();
    let recovery = Recovery::open(
        store.clone(),
        2,
        vec![PgRecoverySettings {
            resource: RESOURCE.into(),
            database_url: db.url("om_recovery", "om_data"),
            database: "om_data".into(),
            role: "om_recovery".into(),
            system_identifier: cluster.into(),
            max_connections: 2,
            statement_timeout_seconds: 5,
        }],
        storage,
        1,
        None,
    )
    .await
    .unwrap();
    let queue = JobQueue::new(
        store.clone(),
        JobLimits {
            max_pending: 64,
            max_running: 4,
            max_request_bytes: 65536,
            lease_seconds: 60,
        },
    )
    .unwrap();
    queue.reclaim_fenced(2).await.unwrap();
    let pending = recovery.pending(None, 5).await.unwrap();
    assert_eq!(pending, op.into_iter().collect::<Vec<_>>());
    if let Some(id) = op {
        let owner = queue.new_worker_identity().await.unwrap();
        let claim = queue
            .claim_recovery(2, &owner, &["create_entity".into()])
            .await
            .unwrap()
            .unwrap();
        assert_eq!(claim.operation_id(), Some(id));
        let verifier = SpaceVerifier(
            PgPool::connect(&db.url("om_reader", "om_data"))
                .await
                .unwrap(),
        );
        let proof = match recovery.recover(id, &verifier).await.unwrap() {
            Execution::Resolved(proof) => proof,
            Execution::Pending { error, .. } => {
                let errors = std::fs::read_to_string(db.root.join("pg.log")).unwrap();
                panic!(
                    "pending {error:?} {:?}",
                    errors
                        .lines()
                        .filter(|l| l.contains("ERROR"))
                        .collect::<Vec<_>>()
                )
            }
            Execution::Replay(r) => panic!("replay {:?}", r.state),
        };
        let publication = Publication::new(
            store.clone(),
            ReadLimits {
                max_resources: 16,
                max_response_bytes: 8 * 1024 * 1024,
                max_active_reads: 8,
                max_wait: Duration::from_secs(2),
                poll_interval: Duration::from_millis(10),
                deadline: Duration::from_secs(5),
            },
        )
        .unwrap();
        publication.publish(proof).await.unwrap();
        queue.finish(&claim).await.unwrap();
        assert!(recovery.pending(None, 5).await.unwrap().is_empty());
    }
    store.close().await;
}

pub async fn barrier(db: &Cluster, stage: &str) -> PgConnection {
    let (name, event) = match stage {
        "claimed" => (
            "om_control",
            "BEFORE INSERT ON openmis_control.operation FOR EACH ROW",
        ),
        "writing" => (
            "om_data",
            "BEFORE INSERT ON openmis_research.space FOR EACH ROW",
        ),
        "prepared" => (
            "om_control",
            "BEFORE UPDATE ON openmis_control.operation FOR EACH ROW WHEN (NEW.decision='commit' AND OLD.decision IS NULL)",
        ),
        "committed" => (
            "om_control",
            "BEFORE UPDATE ON openmis_control.operation FOR EACH ROW WHEN (NEW.state='completed')",
        ),
        _ => panic!(),
    };
    let mut pg = db.admin(name).await;
    sqlx::query("SELECT pg_advisory_lock(83073)")
        .execute(&mut pg)
        .await
        .unwrap();
    let schema = if name == "om_data" {
        "openmis_research"
    } else {
        "openmis_control"
    };
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!("CREATE FUNCTION {schema}.pause_for_test() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN PERFORM pg_advisory_xact_lock(83073); RETURN NEW; END $$; CREATE TRIGGER hold {event} EXECUTE FUNCTION {schema}.pause_for_test()"))).execute(&mut pg).await.unwrap();
    pg
}
pub async fn blocked(pg: &mut PgConnection) -> i32 {
    for _ in 0..250 {
        if let Some(pid) = sqlx::query_scalar(
            "SELECT pid FROM pg_locks WHERE locktype='advisory' AND objid=83073 AND NOT granted",
        )
        .fetch_optional(&mut *pg)
        .await
        .unwrap()
        {
            return pid;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("worker never reached selected boundary")
}
