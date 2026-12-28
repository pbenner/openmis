use crate::process_fixture::StorageFixture;
use openmis_coordination::{
    control::{ControlStore, DatabaseConfig, initialize},
    fencing::{
        DatabaseFenceSettings, DatabaseTarget, FenceInventory, StorageFenceRoots, WorkerKind,
        WorkerTarget, fence_database, retire_container, verify_generation,
    },
    participant::{PgParticipantSettings, PgRecoverySettings},
    storage_participant::StorageSettings,
};
use serde_json::json;
use sqlx::{ConnectOptions, Connection, PgConnection, postgres::PgConnectOptions};
use std::{
    fs,
    os::unix::fs::{MetadataExt, PermissionsExt},
    time::{SystemTime, UNIX_EPOCH},
};

pub struct Generation {
    pub fixture: StorageFixture,
    pub store: ControlStore,
    pub old: String,
    pub roots: StorageFenceRoots,
    recovery: String,
    password: String,
    administrator: PgConnection,
    control_endpoint: String,
}
fn setting(prefix: &str, key: &str) -> String {
    std::env::var(format!("OPENMIS_{prefix}_{key}")).expect("Explicit local fixture required")
}
pub async fn connect(endpoint: &str) -> PgConnection {
    let options: PgConnectOptions = endpoint.parse().unwrap();
    PgConnection::connect_with(&options.disable_statement_logging())
        .await
        .unwrap()
}
async fn sql(connection: &mut PgConnection, value: String) {
    sqlx::raw_sql(sqlx::AssertSqlSafe(value))
        .execute(connection)
        .await
        .unwrap();
}
impl Generation {
    pub async fn create() -> Self {
        let fixture = StorageFixture::launch().await;
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let database = format!("recovery_control_{unique}");
        let old = format!("recovery_old_{unique}");
        let recovery = format!("recovery_executor_{unique}");
        let password = setting("PARTICIPANT_NEXT", "PASSWORD");
        assert!(
            password
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
        );
        let mut administrator = connect(&setting("PARTICIPANT_A", "ADMIN_URL")).await;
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
            let mut url = url::Url::parse(&setting(prefix, "URL")).unwrap();
            url.set_path(&database);
            (
                DatabaseConfig::new(
                    url.to_string(),
                    database.clone(),
                    setting(prefix, "ROLE"),
                    8,
                )
                .unwrap(),
                url.to_string(),
            )
        };
        let (migration, endpoint) = config("CONTROL_MIGRATION_TEST");
        let (runtime, _) = config("CONTROL_RUNTIME_TEST");
        initialize(&migration, runtime.expected_role())
            .await
            .unwrap();
        let store = ControlStore::connect(runtime).await.unwrap();
        store.register_installation(&fixture.installation,json!({"release":"7.0.0","control_only_test":true,"database_versions":{setting("PARTICIPANT_A","DATABASE"):"fixture",setting("PARTICIPANT_B","DATABASE"):"fixture"}})).await.unwrap();
        let mut admin = connect(&endpoint).await;
        sqlx::query("UPDATE openmis_control.installation SET mode='enabled',active_family='openmis',epoch=1 WHERE singleton").execute(&mut admin).await.unwrap();
        admin.close().await.unwrap();
        for suffix in ["A", "B"] {
            let mut admin = connect(&setting(&format!("PARTICIPANT_{suffix}"), "ADMIN_URL")).await;
            sql(&mut admin,format!("GRANT SELECT, INSERT, UPDATE ON public.fixture_counter TO {old}; GRANT EXECUTE ON FUNCTION pg_catalog.pg_control_system() TO {old}; INSERT INTO public.fixture_counter(id,amount) VALUES('{old}',0)")).await;
        }
        let roots = StorageFenceRoots {
            native: fixture.output.join("native"),
            state: fixture.output.join("state"),
            staging: fixture.output.join("staging"),
        };
        for path in [&roots.native, &roots.state, &roots.staging] {
            fs::create_dir(path).unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
        }
        fs::write(roots.native.join("existing"), b"original").unwrap();
        Self {
            fixture,
            store,
            old,
            roots,
            recovery,
            password,
            administrator,
            control_endpoint: endpoint,
        }
    }
    pub fn url(&self, suffix: &str, recovering: bool) -> String {
        let mut url = url::Url::parse(&setting(&format!("PARTICIPANT_{suffix}"), "URL")).unwrap();
        url.set_username(if recovering {
            &self.recovery
        } else {
            &self.old
        })
        .unwrap();
        url.set_password(Some(&self.password)).unwrap();
        url.to_string()
    }
    pub fn native(&self, suffix: &str) -> PgParticipantSettings {
        PgParticipantSettings {
            resource: format!("postgres-{suffix}"),
            database_url: self.url(suffix, false),
            database: setting(&format!("PARTICIPANT_{suffix}"), "DATABASE"),
            role: self.old.clone(),
            system_identifier: setting(&format!("PARTICIPANT_{suffix}"), "SYSTEM_IDENTIFIER"),
            prepare_budget: 32,
            max_connections: 4,
            statement_timeout_seconds: 5,
        }
    }
    pub fn recovery(&self, suffix: &str) -> PgRecoverySettings {
        PgRecoverySettings {
            resource: format!("postgres-{suffix}"),
            database_url: self.url(suffix, true),
            database: setting(&format!("PARTICIPANT_{suffix}"), "DATABASE"),
            role: self.recovery.clone(),
            system_identifier: setting(&format!("PARTICIPANT_{suffix}"), "SYSTEM_IDENTIFIER"),
            max_connections: 4,
            statement_timeout_seconds: 5,
        }
    }
    pub fn storage(&self, epoch: i64) -> StorageSettings {
        let owner = fs::metadata(&self.fixture.output).unwrap();
        StorageSettings {
            resource: "storage-main".into(),
            installation: self.fixture.installation.clone(),
            epoch,
            committed_root: self.roots.native.clone(),
            state_root: self.roots.state.clone(),
            staging_root: self.roots.staging.clone(),
            max_file_bytes: 4096,
            max_changes: 8,
            max_concurrency: 4,
            owner_uid: owner.uid(),
            owner_gid: owner.gid(),
            new_file_mode: 0o600,
            new_directory_mode: 0o700,
        }
    }
    pub async fn fence(&self) {
        let settings = |suffix: &str| DatabaseFenceSettings {
            resource: format!("postgres-{suffix}"),
            database_url: setting(&format!("PARTICIPANT_{suffix}"), "ADMIN_URL"),
            database: setting(&format!("PARTICIPANT_{suffix}"), "DATABASE"),
            system_identifier: setting(&format!("PARTICIPANT_{suffix}"), "SYSTEM_IDENTIFIER"),
            operator_role: "control_admin".into(),
            retired_roles: vec![self.old.clone()],
            recovery_role: self.recovery.clone(),
            timeout_seconds: 5,
        };
        let inventory = FenceInventory {
            databases: ["A", "B"]
                .into_iter()
                .map(|s| {
                    let s = settings(s);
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
                container_id: self.fixture.id.clone(),
                kind: WorkerKind::Storage,
                writable_roots: vec![self.fixture.output.clone()],
                storage: Some(self.roots.clone()),
            }],
        };
        let guard = self.store.begin_fence(1, inventory).await.unwrap();
        let generation = verify_generation(
            &self.fixture.settings(),
            std::slice::from_ref(&self.fixture.id),
        )
        .await
        .unwrap();
        let process = retire_container(self.fixture.settings()).await.unwrap();
        let mut databases = Vec::new();
        for suffix in ["A", "B"] {
            databases.push(fence_database(settings(suffix)).await.unwrap());
        }
        assert_eq!(
            guard
                .finish(databases, vec![process], generation)
                .await
                .unwrap()
                .epoch(),
            2
        );
    }
    pub async fn read(&self, suffix: &str) -> i64 {
        let mut connection = connect(&self.url(suffix, true)).await;
        sql(&mut connection, format!("SET ROLE {}", self.old)).await;
        sqlx::query_scalar("SELECT amount FROM public.fixture_counter WHERE id=$1")
            .bind(&self.old)
            .fetch_one(&mut connection)
            .await
            .unwrap()
    }
    pub async fn contradict_commit_for_test(&self, gid: &str) {
        assert!(
            gid.bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b':' | b'-' | b'_'))
        );
        let mut connection = connect(&self.url("A", false)).await;
        sql(&mut connection, format!("ROLLBACK PREPARED '{gid}'")).await;
    }
    pub async fn undeclared_prepared_for_test(&self) {
        let mut connection = connect(&self.url("A", false)).await;
        sql(
            &mut connection,
            format!(
                "BEGIN; SELECT 1; PREPARE TRANSACTION 'undeclared-{}'",
                self.old
            ),
        )
        .await;
    }
    pub async fn prepared(&self) -> Vec<String> {
        let mut connection = connect(&self.url("A", true)).await;
        sqlx::query_scalar("SELECT gid FROM pg_prepared_xacts WHERE owner=$1 ORDER BY gid")
            .bind(&self.old)
            .fetch_all(&mut connection)
            .await
            .unwrap()
    }
    pub async fn close(self) {
        self.administrator.close().await.unwrap();
        self.store.close().await;
    }
    #[allow(
        dead_code,
        reason = "Publication fault tests use the explicit fixture migration connection."
    )]
    pub async fn control_connection(&self) -> PgConnection {
        connect(&self.control_endpoint).await
    }
}
