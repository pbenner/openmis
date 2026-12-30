use crate::{fixture::Fixture, oidc_fixture};
use openmis_coordination::sessions::SessionIssue;
use openmis_server::{
    auth::sessions::{random_secret, token_digest},
    config::{Config, ConfigInput, ProcessRole},
};
use serde_json::{Value, json};
use sqlx::{
    ConnectOptions,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::{
    collections::BTreeMap,
    fs,
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
};
pub struct Setup {
    pub config: Config,
    pub token: String,
    pub catalog: PathBuf,
}
fn copy_tree(source: &Path, dest: &Path) {
    fs::create_dir(dest).unwrap();
    for item in fs::read_dir(source).unwrap() {
        let item = item.unwrap();
        assert!(!item.file_type().unwrap().is_symlink());
        let path = dest.join(item.file_name());
        if item.file_type().unwrap().is_dir() {
            copy_tree(&item.path(), &path);
        } else {
            fs::copy(item.path(), path).unwrap();
        }
    }
}
pub async fn prepare(f: &Fixture, provider: &oidc_fixture::Fixture, source: &Path) -> Setup {
    let manifest: Value = serde_json::from_slice(
        &fs::read(std::env::var_os("OPENMIS_MODEL_WRITE_FIXTURE").unwrap()).unwrap(),
    )
    .unwrap();
    let native_db: String = sqlx::query_scalar("SELECT current_database()")
        .fetch_one(&f.native)
        .await
        .unwrap();
    let control_db: String = sqlx::query_scalar("SELECT current_database()")
        .fetch_one(&f.admin)
        .await
        .unwrap();
    assert!(
        native_db.starts_with("model_native_")
            && native_db
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_')
    );
    let root = std::env::temp_dir().join(format!(
        "openmis distribution startup ü {}",
        random_secret()
    ));
    fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
    for dir in ["native", "state", "staging", "cache", "temporary"] {
        fs::create_dir(root.join(dir)).unwrap();
    }
    let staged = root.join("staged");
    copy_tree(source, &staged);
    let catalog = root.join("relocated catalog 另一");
    fs::rename(staged, &catalog).unwrap();
    let profile: Value = serde_json::from_str(include_str!(
        "../../../../references/openbis/sources.lock.json"
    ))
    .unwrap();
    // Select the exact already-pinned release archive identity, not a new profile.
    let release = json!({"release":"7.0.0","release_bundle_sha256":profile["releases"][0]["release_bundle"]["sha256"]});
    assert_eq!(release["release_bundle_sha256"].as_str().unwrap().len(), 64);
    fs::write(
        root.join("reference.json"),
        serde_json::to_vec(&release).unwrap(),
    )
    .unwrap();
    sqlx::query("UPDATE openmis_control.installation SET release_manifest=$1 WHERE singleton")
        .bind(&release)
        .execute(&f.admin)
        .await
        .unwrap();
    let reader = format!(
        "catalog_reader_{}",
        random_secret().replace('-', "_").to_ascii_lowercase()
    );
    assert!(
        reader
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
    );
    let password = random_secret();
    assert!(!password.contains('\''));
    let operator: PgConnectOptions =
        fs::read_to_string(manifest["admin_url_file"].as_str().unwrap())
            .unwrap()
            .trim()
            .parse()
            .unwrap();
    let native_admin = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(
            operator
                .clone()
                .database(&native_db)
                .disable_statement_logging(),
        )
        .await
        .unwrap();
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!("CREATE ROLE {reader} LOGIN PASSWORD '{password}'; REVOKE CREATE ON DATABASE {native_db} FROM PUBLIC; REVOKE CREATE ON SCHEMA public FROM PUBLIC; GRANT CONNECT ON DATABASE {native_db} TO {reader}; GRANT USAGE ON SCHEMA public TO {reader}; GRANT SELECT ON ALL TABLES IN SCHEMA public TO {reader};"))).execute(&native_admin).await.unwrap();
    // Native SECURITY DEFINER functions copied with PUBLIC execution are outside
    // the reader boundary. Revoke them only in this freshly provisioned copy.
    sqlx::raw_sql("DO $$ DECLARE p record; BEGIN FOR p IN SELECT oid::regprocedure AS identity FROM pg_proc WHERE prosecdef AND pronamespace='public'::regnamespace LOOP EXECUTE format('REVOKE EXECUTE ON FUNCTION %s FROM PUBLIC',p.identity); END LOOP; END $$;").execute(&native_admin).await.unwrap();
    native_admin.close().await;
    let mut native = url::Url::parse(
        fs::read_to_string(manifest["native_url_file"].as_str().unwrap())
            .unwrap()
            .trim(),
    )
    .unwrap();
    native.set_path(&native_db);
    native.set_username(&reader).unwrap();
    native.set_password(Some(&password)).unwrap();
    let settings =
        fs::read_to_string(Path::new(manifest["root"].as_str().unwrap()).join("private/test.env"))
            .unwrap();
    let settings: BTreeMap<_, _> = settings
        .lines()
        .map(|l| l.split_once('=').unwrap())
        .collect();
    let mut control = url::Url::parse(settings["OPENMIS_CONTROL_RUNTIME_TEST_URL"]).unwrap();
    control.set_path(&control_db);
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    drop(listener);
    let auth = format!(
        r#"origin="https://research.example"
project_authorization=true
project_authorization_users=".*"
session_ttl_seconds=300
[[providers]]
id="catalog-startup"
label="Isolated catalog startup"
kind="oidc"
endpoint="{}"
client_id="fixture-client"
redirect_uri="{}"
allow_loopback_plaintext=true
[[bindings]]
provider_id="catalog-startup"
subject="observer"
native_user_name="fixture_observer"
"#,
        provider.issuer,
        oidc_fixture::REDIRECT
    );
    let auth_path = root.join("auth.toml");
    fs::write(&auth_path, auth).unwrap();
    let text = format!(
        r#"
[installation]
profile_id="openbis-7.0.0"
manifest="reference.json"
[http]
bind="{address}"
request_timeout_seconds=60
[legacy]
read_url_env="TEST_READER"
[control]
url_env="TEST_CONTROL"
database_name="{control_db}"
[worker]
mutation_url_env="TEST_WRITER"
[storage]
committed_root="native"
state_root="state"
staging_root="staging"
cache_root="cache"
temporary_root="temporary"
[resources]
catalog_root="relocated catalog 另一"
[auth]
providers_file="auth.toml"
"#
    );
    let path = root.join("settings.toml");
    fs::write(&path, text).unwrap();
    let config = Config::load_for(
        ProcessRole::Serve,
        ConfigInput {
            file: Some(path),
            base: None,
            environment: BTreeMap::from([
                ("TEST_READER".into(), native.to_string()),
                ("TEST_CONTROL".into(), control.to_string()),
            ]),
            overrides: BTreeMap::new(),
        },
    )
    .unwrap();
    assert!(config.worker.mutation_url.is_none());
    let token = random_secret();
    f.store
        .issue_session(
            SessionIssue {
                id: random_secret(),
                identity_id: f.observer.clone(),
                provider_id: "catalog-startup".into(),
                provider_subject: "observer".into(),
                mode: "bearer".into(),
                token_digest: token_digest(&token),
                csrf_secret: random_secret(),
                ttl_seconds: 300,
                identity_expires_at: None,
            },
            config.auth_config.as_ref().unwrap().limits,
        )
        .await
        .unwrap();
    Setup {
        config,
        token,
        catalog,
    }
}
