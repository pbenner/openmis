use super::process_fixture::StorageFixture;
use openmis_compatibility::assessment::{
    AcceptanceReceipt, InstallationObservation, Profile,
    catalog::{CatalogLimits, CatalogReader, DatabaseBinding},
};
use openmis_coordination::{
    fencing::{DatabaseFenceSettings, DatabaseTarget, FenceInventory, WorkerTarget},
    handover::{DrainKind, DrainPath, HandoverInventory, OperatorInputs},
};
use sha2::{Digest, Sha256};
use sqlx::{
    ConnectOptions, Connection, PgConnection,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::{
    collections::BTreeMap,
    fs,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
pub fn env(key: &str) -> String {
    std::env::var(key).expect("Explicit isolated handover fixture required")
}
pub async fn connect(endpoint: &str) -> PgConnection {
    PgConnection::connect_with(
        &endpoint
            .parse::<PgConnectOptions>()
            .unwrap()
            .disable_statement_logging(),
    )
    .await
    .unwrap()
}
pub async fn sql(connection: &mut PgConnection, value: String) {
    sqlx::raw_sql(sqlx::AssertSqlSafe(value))
        .execute(connection)
        .await
        .unwrap();
}
pub fn role_url(endpoint: &str, role: &str) -> String {
    let mut url = url::Url::parse(endpoint).unwrap();
    url.set_username(role).unwrap();
    url.set_password(Some(&env("OPENMIS_PARTICIPANT_NEXT_PASSWORD")))
        .unwrap();
    url.to_string()
}
pub struct Databases {
    pub settings: Vec<DatabaseFenceSettings>,
    pub old: String,
    pub recovery: String,
    pub outsider: String,
}
pub async fn activate_cli(
    db: &super::isolated::IsolatedStore,
    worker: &StorageFixture,
    handover: &openmis_coordination::handover::Handover,
    inventory: &HandoverInventory,
    input: &OperatorInputs,
    profile: &Profile,
    observed: &InstallationObservation,
) {
    use std::{os::unix::fs::PermissionsExt, process::Command};
    let output = worker
        .output
        .parent()
        .unwrap()
        .join(format!("operator-{}", handover.id));
    fs::create_dir(&output).unwrap();
    fs::set_permissions(&output, fs::Permissions::from_mode(0o700)).unwrap();
    let save = |name: &str, bytes: Vec<u8>| {
        let path = output.join(name);
        fs::write(&path, bytes).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        path
    };
    let database: String = sqlx::query_scalar("SELECT current_database()")
        .fetch_one(&db.admin)
        .await
        .unwrap();
    let mut endpoint = url::Url::parse(&env("OPENMIS_CONTROL_RUNTIME_TEST_URL")).unwrap();
    endpoint.set_path(&database);
    save("control.url", endpoint.as_str().as_bytes().to_vec());
    let mut databases = Vec::new();
    for (index, d) in input.databases.iter().enumerate() {
        let name = format!("database-{index}.url");
        save(&name, d.database_url.as_bytes().to_vec());
        databases.push(serde_json::json!({"resource":d.resource,"connection":{"url_file":name,"database":d.database,"role":d.operator_role},"system_identifier":d.system_identifier,"retired_roles":d.retired_roles,"recovery_role":d.recovery_role}));
    }
    save(
        "component-profile.json",
        serde_json::to_vec(profile).unwrap(),
    );
    save("observed.json", serde_json::to_vec(observed).unwrap());
    let config = serde_json::json!({"physical":{"installation":worker.installation,"epoch":handover.old_epoch,"control":{"url_file":"control.url","database":database,"role":env("OPENMIS_CONTROL_RUNTIME_TEST_ROLE")},"databases":databases,"workers":[{"resource":"native-storage","container_id":worker.id,"kind":"storage","writable_roots":[worker.output],"readonly_files":[worker.probe],"storage":null}],"engine":worker.command,"engine_environment":worker.environment,"timeout_seconds":15,"report":"report.json"},"databases":inventory.databases,"drains":inventory.drains,"compatibility_report_id":handover.compatibility_report_id,"handover_id":handover.id,"action":"activate","profile":"component-profile.json","observation":"observed.json"});
    let config = save("handover.json", serde_json::to_vec_pretty(&config).unwrap());
    let result = Command::new(env("OPENMIS_HANDOVER_CLI"))
        .current_dir(&output)
        .args([
            "handover",
            "--target",
            "openbis-7.0.0",
            "--to",
            if handover.target_family == openmis_coordination::handover::Family::Openmis {
                "openmis"
            } else {
                "legacy"
            },
            "--fixture-only",
            "--operator-config",
        ])
        .arg(config)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "Operator CLI failed: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let report: serde_json::Value =
        serde_json::from_slice(&fs::read(output.join("report.json")).unwrap()).unwrap();
    assert_eq!(report["status"], "verified_transition");
    assert_eq!(report["handover"]["new_epoch"], handover.old_epoch + 1);
}
impl Databases {
    pub async fn next_generation(&mut self, epoch: i64) {
        let next = format!("{}_g{epoch}", self.old);
        let password = env("OPENMIS_PARTICIPANT_NEXT_PASSWORD");
        assert!(
            password
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
        );
        let mut admin = connect(&self.settings[0].database_url).await;
        sql(&mut admin,format!("CREATE ROLE {next} LOGIN NOINHERIT NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS PASSWORD '{password}'; GRANT {} TO {next} WITH INHERIT FALSE, SET TRUE, ADMIN FALSE; GRANT {next} TO {} WITH INHERIT FALSE, SET TRUE, ADMIN FALSE",self.old,self.recovery)).await;
        for db in &mut self.settings {
            sql(
                &mut admin,
                format!("GRANT CONNECT ON DATABASE {} TO {next}", db.database),
            )
            .await;
            db.retired_roles = vec![next.clone()];
        }
        admin.close().await.unwrap();
        self.old = next;
    }
    pub async fn create() -> Self {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let old = format!("handover_old_{unique}");
        let recovery = format!("handover_recovery_{unique}");
        let outsider = format!("handover_unknown_{unique}");
        let endpoint = env("OPENMIS_PARTICIPANT_A_ADMIN_URL");
        let mut admin = connect(&endpoint).await;
        let password = env("OPENMIS_PARTICIPANT_NEXT_PASSWORD");
        assert!(
            password
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
        );
        for role in [&old, &recovery, &outsider] {
            sql(&mut admin,format!("CREATE ROLE {role} LOGIN NOINHERIT NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS PASSWORD '{password}'")).await;
        }
        sql(
            &mut admin,
            format!("GRANT {old} TO {recovery} WITH INHERIT FALSE, SET TRUE, ADMIN FALSE"),
        )
        .await;
        let mut settings = Vec::new();
        for name in ["main", "messages", "pathinfo"] {
            let template = env(&format!("OPENMIS_NATIVE_{}_DATABASE", name.to_uppercase()));
            assert!(
                template
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'_')
            );
            let database = format!("handover_{name}_{unique}");
            sql(
                &mut admin,
                format!(
                    "CREATE DATABASE {database} TEMPLATE {template} OWNER fixture_native_owner"
                ),
            )
            .await;
            sql(&mut admin,format!("REVOKE CONNECT ON DATABASE {database} FROM PUBLIC; GRANT CONNECT ON DATABASE {database} TO {old},{recovery}")).await;
            let mut url = url::Url::parse(&endpoint).unwrap();
            url.set_path(&database);
            let database_url = url.to_string();
            let mut native = connect(&database_url).await;
            sql(&mut native,format!("GRANT USAGE ON SCHEMA public TO {old}; GRANT SELECT, INSERT, UPDATE, DELETE ON ALL TABLES IN SCHEMA public TO {old}; GRANT USAGE, SELECT ON ALL SEQUENCES IN SCHEMA public TO {old}")).await;
            if name == "main" {
                sql(&mut native,format!("GRANT CONNECT ON DATABASE {database} TO {outsider}; GRANT USAGE ON SCHEMA public TO {outsider}; GRANT UPDATE ON public.samples_all TO {outsider}")).await;
            }
            native.close().await.unwrap();
            settings.push(DatabaseFenceSettings {
                resource: name.into(),
                database_url,
                database,
                system_identifier: env("OPENMIS_NATIVE_MAIN_SYSTEM_IDENTIFIER"),
                operator_role: "control_admin".into(),
                retired_roles: vec![old.clone()],
                recovery_role: recovery.clone(),
                timeout_seconds: 10,
            });
        }
        admin.close().await.unwrap();
        Self {
            settings,
            old,
            recovery,
            outsider,
        }
    }
    pub fn configuration(&self, worker: &StorageFixture) -> (HandoverInventory, OperatorInputs) {
        let mut drains = Vec::new();
        for (resource, kind) in [
            ("journal", DrainKind::Journal),
            ("queue", DrainKind::Queue),
            ("transfer", DrainKind::Transfer),
        ] {
            let path = worker.output.join(resource);
            fs::create_dir(&path).unwrap();
            let native_command_queue = kind == DrainKind::Queue;
            let path = if native_command_queue {
                let file = path.join("commandQueue");
                let mut bytes = [-123_456_789i32, 20, 20]
                    .into_iter()
                    .flat_map(i32::to_be_bytes)
                    .collect::<Vec<_>>();
                bytes.extend([0; 8]);
                fs::write(&file, bytes).unwrap();
                file
            } else {
                path
            };
            drains.push(DrainPath {
                resource: resource.into(),
                kind,
                path,
                native_command_queue,
            });
        }
        let fence = FenceInventory {
            databases: self
                .settings
                .iter()
                .map(|d| DatabaseTarget {
                    resource: d.resource.clone(),
                    database: d.database.clone(),
                    system_identifier: d.system_identifier.clone(),
                    retired_roles: d.retired_roles.clone(),
                    recovery_role: d.recovery_role.clone(),
                })
                .collect(),
            workers: vec![WorkerTarget {
                resource: "native-storage".into(),
                container_id: worker.id.clone(),
                kind: worker.settings().kind,
                writable_roots: vec![worker.output.clone()],
                storage: None,
            }],
        };
        (
            HandoverInventory {
                fence,
                databases: BTreeMap::from([
                    ("main".into(), "main".into()),
                    ("messages".into(), "messages".into()),
                    ("pathinfo".into(), "pathinfo".into()),
                ]),
                drains,
            },
            OperatorInputs {
                databases: self.settings.clone(),
                workers: vec![worker.settings()],
            },
        )
    }
    pub async fn component_profile(&self) -> (Profile, InstallationObservation) {
        let mut p = Profile::from_json(include_bytes!(
            "../../../../fixtures/openbis-7.0.0/compatibility-profile.json"
        ))
        .unwrap();
        let mut o = InstallationObservation::from_json(include_bytes!(
            "../../../../fixtures/openbis-7.0.0/assessment-observation.json"
        ))
        .unwrap();
        p.id = "handover-component-fixture-only".into();
        for d in &self.settings {
            let pool = PgPoolOptions::new()
                .max_connections(1)
                .connect_with(
                    d.database_url
                        .parse::<PgConnectOptions>()
                        .unwrap()
                        .disable_statement_logging(),
                )
                .await
                .unwrap();
            let reader = CatalogReader::new(
                pool.clone(),
                DatabaseBinding {
                    database: d.database.clone(),
                    system_identifier: d.system_identifier.clone(),
                },
                CatalogLimits {
                    max_rows: 100_000,
                    max_bytes: 67_108_864,
                    deadline: Duration::from_secs(30),
                },
            )
            .unwrap();
            let observed = reader.inspect().await.unwrap();
            pool.close().await;
            p.databases.get_mut(&d.resource).unwrap().catalog = observed.catalog.clone();
            o.databases.insert(d.resource.clone(), observed);
        }
        p.schema_revision = format!(
            "{:x}",
            Sha256::digest(
                serde_json::to_vec(&serde_json::to_value(&p.databases).unwrap()).unwrap()
            )
        );
        // Synthetic policy inputs exercise activation. They are never published
        // as a release profile or represented as full native acceptance receipts.
        for case in p.required_acceptance.clone() {
            p.acceptance.insert(
                case,
                AcceptanceReceipt {
                    passed: true,
                    artifact_sha256: "a".repeat(64),
                    adapter_revision: p.adapter_revision.clone(),
                    bundle_sha256: p.artifacts.bundle_sha256.clone(),
                    schema_revision: p.schema_revision.clone(),
                },
            );
        }
        (p, o)
    }
}
