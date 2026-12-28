#[path = "support/process_fixture.rs"]
mod process_fixture;
use openmis_coordination::{
    control::{ControlStore, DatabaseConfig, initialize},
    decision::DecisionInput,
    fencing::{
        DatabaseFenceSettings, DatabaseTarget, FenceError, FenceInventory, StorageFenceRoots,
        WorkerKind, WorkerTarget, fence_database, retire_container, verify_generation,
    },
    installation::WriteMode,
    operation::{AdmissionEvidence, OperationLimits, OperationRequest, Outcome, RequestIdentity},
    participant::{
        ParticipantState, PgParticipant, PgParticipantSettings, PgRecoveryParticipant,
        PgRecoverySettings,
    },
    storage_participant::{StorageParticipant, StorageSettings},
};
use process_fixture::StorageFixture;
use serde_json::json;
use sqlx::{ConnectOptions, Connection, PgConnection, postgres::PgConnectOptions};
use std::{
    collections::BTreeMap,
    fs,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

fn setting(prefix: &str, key: &str) -> String {
    std::env::var(format!("OPENMIS_{prefix}_{key}"))
        .expect("Explicit local fencing database fixture required")
}
async fn connect(endpoint: &str) -> PgConnection {
    let options: PgConnectOptions = endpoint.parse().unwrap();
    PgConnection::connect_with(&options.disable_statement_logging())
        .await
        .unwrap()
}
fn role_url(suffix: &str, role: &str, password: &str) -> String {
    let mut url = url::Url::parse(&setting(&format!("PARTICIPANT_{suffix}"), "URL")).unwrap();
    url.set_username(role).unwrap();
    url.set_password(Some(password)).unwrap();
    url.to_string()
}
async fn sql(connection: &mut PgConnection, value: String) {
    sqlx::raw_sql(sqlx::AssertSqlSafe(value))
        .execute(connection)
        .await
        .unwrap();
}
#[tokio::test]
async fn only_complete_physical_proofs_transfer_recovery_ownership() {
    scenario(false).await;
}
#[tokio::test]
async fn operator_cli_uses_private_file_relative_settings_outside_the_checkout() {
    scenario(true).await;
}
async fn scenario(through_cli: bool) {
    let fixture = StorageFixture::launch().await;
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let database = format!("fence_control_{unique}");
    let old = format!("controller_old_{unique}");
    let recovery = format!("controller_recovery_{unique}");
    let password = setting("PARTICIPANT_NEXT", "PASSWORD");
    assert!(
        password
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
    );
    let mut administrator = connect(&setting("PARTICIPANT_A", "ADMIN_URL")).await;
    // Both cases alter the shared fixture table/function ACLs. Serialize fixture
    // DDL across processes without weakening the product concurrency assertions.
    sqlx::query("SELECT pg_advisory_lock(hashtextextended('openmis-fixture-controller',0))")
        .execute(&mut administrator)
        .await
        .unwrap();
    sql(
        &mut administrator,
        format!("CREATE DATABASE {database} OWNER fixture_migrator"),
    )
    .await;
    for role in [&old, &recovery] {
        sql(&mut administrator,format!("CREATE ROLE {role} LOGIN NOINHERIT NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS PASSWORD '{password}'")).await;
    }
    sql(
        &mut administrator,
        format!("GRANT {old} TO {recovery} WITH INHERIT FALSE, SET TRUE, ADMIN FALSE"),
    )
    .await;
    let config = |prefix: &str| {
        let mut endpoint = url::Url::parse(&setting(prefix, "URL")).unwrap();
        endpoint.set_path(&database);
        (
            DatabaseConfig::new(
                endpoint.to_string(),
                database.clone(),
                setting(prefix, "ROLE"),
                4,
            )
            .unwrap(),
            endpoint.to_string(),
        )
    };
    let (migration, migration_url) = config("CONTROL_MIGRATION_TEST");
    let (runtime, runtime_url) = config("CONTROL_RUNTIME_TEST");
    initialize(&migration, runtime.expected_role())
        .await
        .unwrap();
    let store = ControlStore::connect(runtime.clone()).await.unwrap();
    store.register_installation(&fixture.installation,json!({"release":"7.0.0","control_only_test":true,"database_versions":{setting("PARTICIPANT_A","DATABASE"):"fixture",setting("PARTICIPANT_B","DATABASE"):"fixture"}})).await.unwrap();
    let mut control_admin = connect(&migration_url).await;
    sqlx::query("UPDATE openmis_control.installation SET active_family='openmis',mode='enabled',epoch=1 WHERE singleton").execute(&mut control_admin).await.unwrap();
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let storage_roots = StorageFenceRoots {
        native: fixture.output.join("native"),
        state: fixture.output.join("state"),
        staging: fixture.output.join("staging"),
    };
    for path in [
        &storage_roots.native,
        &storage_roots.state,
        &storage_roots.staging,
    ] {
        fs::create_dir(path).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let owner = fs::metadata(&fixture.output).unwrap();
    // Controller preflight registers identities; this handle is closed before
    // fencing. The only live fixture storage writer is the managed container.
    let registered = StorageParticipant::open(
        store.clone(),
        StorageSettings {
            resource: "storage-main".into(),
            installation: fixture.installation.clone(),
            epoch: 1,
            committed_root: storage_roots.native.clone(),
            state_root: storage_roots.state.clone(),
            staging_root: storage_roots.staging.clone(),
            max_file_bytes: 4096,
            max_changes: 4,
            max_concurrency: 1,
            owner_uid: owner.uid(),
            owner_gid: owner.gid(),
            new_file_mode: 0o600,
            new_directory_mode: 0o700,
        },
        None,
    )
    .await
    .unwrap();
    drop(registered);
    let mut drivers = Vec::new();
    let mut admissions = Vec::new();
    let database_settings = |suffix: &str| DatabaseFenceSettings {
        resource: format!("postgres-{suffix}"),
        database_url: setting(&format!("PARTICIPANT_{suffix}"), "ADMIN_URL"),
        database: setting(&format!("PARTICIPANT_{suffix}"), "DATABASE"),
        system_identifier: setting(&format!("PARTICIPANT_{suffix}"), "SYSTEM_IDENTIFIER"),
        operator_role: "control_admin".into(),
        retired_roles: vec![old.clone()],
        recovery_role: recovery.clone(),
        timeout_seconds: 5,
    };
    for suffix in ["A", "B"] {
        let mut admin = connect(&setting(&format!("PARTICIPANT_{suffix}"), "ADMIN_URL")).await;
        sql(&mut admin,format!("GRANT SELECT, INSERT, UPDATE ON public.fixture_counter TO {old}; GRANT EXECUTE ON FUNCTION pg_catalog.pg_control_system() TO {old}; INSERT INTO public.fixture_counter(id,amount) VALUES('{old}',0)")).await;
        let driver = PgParticipant::connect(PgParticipantSettings {
            resource: format!("postgres-{suffix}"),
            database_url: role_url(suffix, &old, &password),
            database: setting(&format!("PARTICIPANT_{suffix}"), "DATABASE"),
            role: old.clone(),
            system_identifier: setting(&format!("PARTICIPANT_{suffix}"), "SYSTEM_IDENTIFIER"),
            prepare_budget: 32,
            max_connections: 2,
            statement_timeout_seconds: 5,
        })
        .await
        .unwrap();
        admissions.push(driver.admission().await.unwrap());
        drivers.push(driver);
    }
    let request = OperationRequest {
        principal: old.clone(),
        idempotency_key: format!("fencing-{unique}"),
        identity: RequestIdentity {
            operation_id: "update_entity".into(),
            target: old.clone(),
            payload: json!({"value":1}),
            preconditions: BTreeMap::new(),
        },
    };
    let op = store
        .admit_operation(
            request,
            1,
            OperationLimits {
                max_pending: 100,
                max_request_bytes: 4096,
                max_targets: 4,
            },
            || async {
                Ok(AdmissionEvidence {
                    participants: admissions,
                    allocated_ids: vec![old.clone()],
                    targets: vec![old.clone()],
                })
            },
        )
        .await
        .unwrap()
        .operation;
    for (driver, ticket) in drivers
        .iter()
        .zip(store.participants(&op.id, 1).await.unwrap())
    {
        let mut tx = driver.begin(&store, ticket).await.unwrap();
        sqlx::query("UPDATE public.fixture_counter SET amount=amount+1 WHERE id=$1")
            .bind(&old)
            .execute(tx.connection())
            .await
            .unwrap();
        tx.prepare().await.unwrap();
    }
    store
        .record_decision(
            &op.id,
            1,
            DecisionInput {
                outcome: Outcome::Commit,
                result_body: Some(json!({"kind":"entity","value":{"id":old}}).to_string()),
                result_identity: Some(json!({"kind":"entity","id":old})),
                error_code: None,
                max_result_bytes: 4096,
            },
        )
        .await
        .unwrap();
    let tickets = store.participants(&op.id, 1).await.unwrap();
    let inventory = FenceInventory {
        databases: ["A", "B"]
            .into_iter()
            .map(|suffix| {
                let s = database_settings(suffix);
                DatabaseTarget {
                    resource: s.resource,
                    database: s.database,
                    system_identifier: s.system_identifier,
                    retired_roles: s.retired_roles,
                    recovery_role: s.recovery_role,
                }
            })
            .collect(),
        workers: vec![WorkerTarget {
            resource: "storage-main".into(),
            container_id: fixture.id.clone(),
            kind: WorkerKind::Storage,
            writable_roots: vec![fixture.output.clone()],
            storage: Some(storage_roots.clone()),
        }],
    };
    let mut incomplete = inventory.clone();
    incomplete.databases.pop();
    assert!(matches!(
        store.begin_fence(1, incomplete).await,
        Err(FenceError::Incomplete)
    ));
    let mut missing = inventory.clone();
    missing.workers[0].storage = None;
    assert!(matches!(
        store.begin_fence(1, missing).await,
        Err(FenceError::Incomplete)
    ));
    let mut wrong = inventory.clone();
    wrong.workers[0].storage.as_mut().unwrap().native = fixture.output.clone();
    assert!(matches!(
        store.begin_fence(1, wrong).await,
        Err(FenceError::WrongIdentity)
    ));
    let mut uncovered = inventory.clone();
    uncovered.workers[0].writable_roots = vec![storage_roots.native.clone()];
    assert!(matches!(
        store.begin_fence(1, uncovered).await,
        Err(FenceError::UnsafeIsolation)
    ));
    let guard = store.begin_fence(1, inventory.clone()).await.unwrap();
    let peer = ControlStore::connect(runtime).await.unwrap();
    assert!(matches!(
        peer.begin_fence(1, inventory.clone()).await,
        Err(FenceError::Busy)
    ));
    let inspected: serde_json::Value =
        serde_json::from_slice(&fixture.engine(&["inspect", &fixture.id]).stdout).unwrap();
    let image = inspected[0]["ImageName"].as_str().unwrap();
    let label = format!("openmis.installation={}", fixture.installation);
    let extra = fixture.engine(&[
        "create",
        "--label",
        &label,
        "--label",
        "openmis.epoch=1",
        "--network",
        "none",
        "--entrypoint",
        "/bin/true",
        image,
    ]);
    assert!(extra.status.success());
    let extra = String::from_utf8(extra.stdout).unwrap().trim().to_owned();
    assert!(matches!(
        verify_generation(&fixture.settings(), std::slice::from_ref(&fixture.id)).await,
        Err(FenceError::Incomplete)
    ));
    assert_eq!(store.installation().await.unwrap().unwrap().epoch, 1);
    assert!(fixture.engine(&["rm", &extra]).status.success());
    assert_eq!(
        guard
            .finish(
                vec![],
                vec![],
                verify_generation(&fixture.settings(), std::slice::from_ref(&fixture.id))
                    .await
                    .unwrap()
            )
            .await
            .unwrap_err(),
        FenceError::Incomplete
    );
    let current = store.installation().await.unwrap().unwrap();
    assert_eq!(current.epoch, 1);
    assert_eq!(current.mode, WriteMode::Blocked);
    assert!(store.decision_permit(&op.id, 1).await.is_err());
    assert!(store.decision_permit(&op.id, 2).await.is_err());
    assert!(store.participants(&op.id, 1).await.is_err());
    assert!(store.participants(&op.id, 2).await.is_err());
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let guard = loop {
        match store.begin_fence(1, inventory.clone()).await {
            Ok(g) => break g,
            Err(FenceError::Busy) if tokio::time::Instant::now() < deadline => {
                tokio::time::sleep(Duration::from_millis(10)).await
            }
            Err(e) => panic!("Cannot reacquire controller: {e:?}"),
        }
    };
    let mut unreachable = database_settings("A");
    let mut endpoint = url::Url::parse(&unreachable.database_url).unwrap();
    endpoint.query_pairs_mut().append_pair(
        "host",
        fixture.output.join("absent-socket").to_str().unwrap(),
    );
    unreachable.database_url = endpoint.to_string();
    unreachable.timeout_seconds = 1;
    assert_eq!(
        fence_database(unreachable).await.unwrap_err(),
        FenceError::Unavailable
    );
    assert_eq!(store.installation().await.unwrap().unwrap().epoch, 1);
    let remaining: i64 =
        sqlx::query_scalar("SELECT count(*) FROM pg_prepared_xacts WHERE owner=$1")
            .bind(&old)
            .fetch_one(&mut administrator)
            .await
            .unwrap();
    assert_eq!(remaining, 2);
    let recovery_epoch = if through_cli {
        guard.release().await.unwrap();
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        let private = fixture
            .output
            .with_file_name(format!("operator-private-{unique}"));
        fs::DirBuilder::new().mode(0o700).create(&private).unwrap();
        let save = |name: &str, value: &str| {
            let path = private.join(name);
            fs::write(&path, value).unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
        };
        save("control.url", &runtime_url);
        let mut databases = Vec::new();
        for suffix in ["A", "B"] {
            let settings = database_settings(suffix);
            let url_file = format!("{suffix}.url");
            save(&url_file, &settings.database_url);
            databases.push(json!({"resource":settings.resource,"connection":{"url_file":url_file,"database":settings.database,"role":settings.operator_role},"system_identifier":settings.system_identifier,"retired_roles":settings.retired_roles,"recovery_role":settings.recovery_role}));
        }
        let config = json!({"installation":fixture.installation,"epoch":1,"control":{"url_file":"control.url","database":database,"role":setting("CONTROL_RUNTIME_TEST","ROLE")},"databases":databases,"workers":[{"resource":"storage-main","container_id":fixture.id,"kind":"storage","writable_roots":[fixture.output],"readonly_files":[fixture.probe],"storage":storage_roots}],"engine":fixture.command,"engine_environment":fixture.environment,"timeout_seconds":15,"report":"fence-report.json"});
        save(
            "operator.json",
            &serde_json::to_string_pretty(&config).unwrap(),
        );
        let executable = std::env::var("OPENMIS_FENCE_CLI")
            .expect("Explicit built xtask required for operator controller acceptance");
        assert!(std::path::Path::new(&executable).is_absolute());
        let result = tokio::time::timeout(
            Duration::from_secs(60),
            tokio::process::Command::new(executable)
                .args(["fence", "--config"])
                .arg(private.join("operator.json"))
                .current_dir(&fixture.output)
                .kill_on_drop(true)
                .output(),
        )
        .await
        .unwrap()
        .unwrap();
        assert!(
            result.status.success(),
            "Operator controller failed: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        let report: serde_json::Value =
            serde_json::from_slice(&fs::read(private.join("fence-report.json")).unwrap()).unwrap();
        assert_eq!(report["status"], "fenced");
        assert_eq!(report["write_admission"], "blocked");
        report["recovery_epoch"].as_i64().unwrap()
    } else {
        let generation = verify_generation(&fixture.settings(), std::slice::from_ref(&fixture.id))
            .await
            .unwrap();
        let process = retire_container(fixture.settings()).await.unwrap();
        let mut proofs = Vec::new();
        for suffix in ["A", "B"] {
            let proof = fence_database(database_settings(suffix)).await.unwrap();
            assert_eq!(proof.prepared_ids().len(), 1);
            proofs.push(proof);
        }
        guard
            .finish(proofs, vec![process], generation)
            .await
            .unwrap()
            .epoch()
    };
    assert_eq!(recovery_epoch, 2);
    let current = store.installation().await.unwrap().unwrap();
    assert_eq!(current.epoch, 2);
    assert_eq!(current.mode, WriteMode::Blocked);
    assert!(store.decision_permit(&op.id, 1).await.is_err());
    assert!(store.decision_permit(&op.id, 2).await.unwrap().is_some());
    assert!(store.participants(&op.id, 1).await.is_err());
    assert_eq!(store.participants(&op.id, 2).await.unwrap().len(), 2);
    let recovering = store.operation_for(&old, &op.id).await.unwrap().unwrap();
    assert_eq!(recovering.owner_epoch, 2);
    assert_eq!(
        recovering.state,
        openmis_coordination::operation::OperationState::Recovering
    );
    assert_eq!(
        store.decision(&op.id).await.unwrap().unwrap().outcome,
        Outcome::Commit
    );
    // The production recovery driver follows the durable decision, assumes the
    // fenced original owner and resolves without exposing a business-SQL connection.
    let permit = store.decision_permit(&op.id, 2).await.unwrap().unwrap();
    for (suffix, ticket) in ["A", "B"].into_iter().zip(&tickets) {
        assert_eq!(
            store.decision(&op.id).await.unwrap().unwrap().outcome,
            Outcome::Commit
        );
        let resolver = PgRecoveryParticipant::connect(
            store.clone(),
            2,
            PgRecoverySettings {
                resource: format!("postgres-{suffix}"),
                database_url: role_url(suffix, &recovery, &password),
                database: setting(&format!("PARTICIPANT_{suffix}"), "DATABASE"),
                role: recovery.clone(),
                system_identifier: setting(&format!("PARTICIPANT_{suffix}"), "SYSTEM_IDENTIFIER"),
                max_connections: 2,
                statement_timeout_seconds: 5,
            },
        )
        .await
        .unwrap();
        resolver.resolve(&permit, ticket).await.unwrap();
        resolver.resolve(&permit, ticket).await.unwrap();
        let mut executor = connect(&role_url(suffix, &recovery, &password)).await;
        sql(&mut executor, format!("SET ROLE {old}")).await;
        let amount: i64 =
            sqlx::query_scalar("SELECT amount FROM public.fixture_counter WHERE id=$1")
                .bind(&old)
                .fetch_one(&mut executor)
                .await
                .unwrap();
        assert_eq!(amount, 1);
    }
    assert!(
        store
            .participants(&op.id, 2)
            .await
            .unwrap()
            .iter()
            .all(|p| p.state() == ParticipantState::Committed)
    );
    fs::write(fixture.output.join("release"), b"resume stale process").unwrap();
    assert!(!fixture.engine(&["start", &fixture.id]).status.success());
    assert_eq!(
        fs::read(fixture.output.join("held-file")).unwrap(),
        b"original"
    );
    assert!(
        sqlx::query("DELETE FROM openmis_control.writer_fence")
            .execute(&mut control_admin)
            .await
            .is_err()
    );
    fs::write(fixture.output.join("controller-evidence.json"),serde_json::to_vec_pretty(&json!({"control_database":database,"operation":op.id,"old_epoch":1,"new_epoch":recovery_epoch,"mode":"blocked","decision":"commit","database_values":[1,1],"stale_file_write":false})).unwrap()).unwrap();
    peer.close().await;
    store.close().await;
}
