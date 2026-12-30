use super::*;
use openmis_compatibility::openbis_7_0::storage::{AuxiliaryIdentity, AuxiliaryKind};
use openmis_coordination::{
    participant::PgParticipantSettings, storage_participant::StorageSettings,
};
use sqlx::{
    ConnectOptions, PgPool,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::{
    fs,
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::PathBuf,
};

pub async fn pool(url: &str) -> PgPool {
    let options: PgConnectOptions = url.parse().unwrap();
    PgPoolOptions::new()
        .max_connections(4)
        .connect_with(options.disable_statement_logging())
        .await
        .unwrap()
}
pub struct Auxiliary {
    pub settings: Option<PgParticipantSettings>,
    pub identity: AuxiliaryIdentity,
    pub pool: PgPool,
}
pub async fn auxiliary() -> Vec<Auxiliary> {
    let manifest = PathBuf::from(
        std::env::var_os("OPENMIS_AFS_WRITE_FIXTURE")
            .expect("Explicit isolated AFS auxiliary fixture required"),
    );
    assert!(manifest.is_absolute());
    let m: Value = serde_json::from_slice(&fs::read(manifest).unwrap()).unwrap();
    assert_eq!(m["state"], "ready");
    assert_eq!(m["fixture_only"], true);
    assert_eq!(
        m["copy_manifest"],
        std::env::var("OPENMIS_MODEL_WRITE_FIXTURE").unwrap()
    );
    let source: Value =
        serde_json::from_slice(&fs::read(m["copy_manifest"].as_str().unwrap()).unwrap()).unwrap();
    let admin = pool(
        fs::read_to_string(source["admin_url_file"].as_str().unwrap())
            .unwrap()
            .trim(),
    )
    .await;
    let unique: String = sqlx::query_scalar("SELECT replace(gen_random_uuid()::text,'-','')")
        .fetch_one(&admin)
        .await
        .unwrap();
    let mut result = Vec::new();
    for (name, kind) in [
        ("messages", AuxiliaryKind::Messages),
        ("pathinfo", AuxiliaryKind::PathInfo),
    ] {
        let template = m["templates"][name]["database"].as_str().unwrap();
        assert!(
            template.starts_with("afs_")
                && template.len() <= 63
                && template
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        );
        let database = format!("afs_test_{name}_{unique}");
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "CREATE DATABASE {database} TEMPLATE {template} OWNER model_owner"
        )))
        .execute(&admin)
        .await
        .unwrap();
        let text = fs::read_to_string(m["templates"][name]["url_file"].as_str().unwrap()).unwrap();
        let mut endpoint = url::Url::parse(text.trim()).unwrap();
        endpoint.set_path(&database);
        let connection = pool(endpoint.as_str()).await;
        let system: String =
            sqlx::query_scalar("SELECT system_identifier::text FROM pg_control_system()")
                .fetch_one(&connection)
                .await
                .unwrap();
        let identity = AuxiliaryIdentity {
            kind,
            database: database.clone(),
            system_identifier: system.clone(),
        };
        identity
            .verify_in(&mut connection.acquire().await.unwrap())
            .await
            .unwrap();
        result.push(Auxiliary {
            settings: Some(PgParticipantSettings {
                resource: format!("afs-{name}"),
                database_url: endpoint.to_string(),
                database,
                role: "model_writer".into(),
                system_identifier: system,
                prepare_budget: 32,
                max_connections: 4,
                statement_timeout_seconds: 30,
            }),
            identity,
            pool: connection,
        });
    }
    admin.close().await;
    result
}
pub async fn storage(f: &model_fixture::Fixture) -> StorageSettings {
    let unique: String = sqlx::query_scalar("SELECT gen_random_uuid()::text")
        .fetch_one(&f.admin)
        .await
        .unwrap();
    let installation: String =
        sqlx::query_scalar("SELECT id FROM openmis_control.installation WHERE singleton")
            .fetch_one(&f.admin)
            .await
            .unwrap();
    let base = PathBuf::from(
        std::env::var_os("OPENMIS_STORAGE_TEST_ROOT")
            .expect("Explicit isolated filesystem output root required"),
    );
    assert!(base.is_absolute());
    let root = base.join(unique);
    for name in ["native", "state", "staging"] {
        let path = root.join(name);
        fs::create_dir_all(&path).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    }
    fs::create_dir(root.join("native/share ü")).unwrap();
    let stat = fs::metadata(&root).unwrap();
    StorageSettings {
        resource: "afs-storage".into(),
        installation,
        epoch: 1,
        committed_root: root.join("native"),
        state_root: root.join("state"),
        staging_root: root.join("staging"),
        max_file_bytes: 1048576,
        max_changes: 32,
        max_concurrency: 4,
        owner_uid: stat.uid(),
        owner_gid: stat.gid(),
        new_file_mode: 0o640,
        new_directory_mode: 0o750,
    }
}
