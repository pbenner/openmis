use openmis_coordination::control::{ControlStore, DatabaseConfig, initialize};
use serde_json::json;
use sqlx::{
    ConnectOptions,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::time::{SystemTime, UNIX_EPOCH};
pub struct IsolatedStore {
    pub store: ControlStore,
    pub admin: sqlx::PgPool,
    pub installation: String,
}
pub async fn create() -> IsolatedStore {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let database = format!("storage_control_{unique}");
    let installation = format!("storage-control-{unique}");
    let options: PgConnectOptions = std::env::var("OPENMIS_PARTICIPANT_A_ADMIN_URL")
        .expect("Explicit local fixture administrator URL required")
        .parse()
        .unwrap();
    let administrator = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(options.disable_statement_logging())
        .await
        .unwrap();
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "CREATE DATABASE {database} OWNER fixture_migrator"
    )))
    .execute(&administrator)
    .await
    .unwrap();
    let config = |prefix: &str| {
        let mut endpoint =
            url::Url::parse(&std::env::var(format!("OPENMIS_{prefix}_URL")).unwrap()).unwrap();
        endpoint.set_path(&database);
        (
            DatabaseConfig::new(
                endpoint.to_string(),
                database.clone(),
                std::env::var(format!("OPENMIS_{prefix}_ROLE")).unwrap(),
                8,
            )
            .unwrap(),
            endpoint.to_string(),
        )
    };
    let (migration, endpoint) = config("CONTROL_MIGRATION_TEST");
    let (runtime, _) = config("CONTROL_RUNTIME_TEST");
    initialize(&migration, runtime.expected_role())
        .await
        .unwrap();
    let store = ControlStore::connect(runtime).await.unwrap();
    store
        .register_installation(
            &installation,
            json!({"release":"7.0.0","control_only_test":true}),
        )
        .await
        .unwrap();
    let options: PgConnectOptions = endpoint.parse().unwrap();
    let admin = PgPoolOptions::new()
        .max_connections(2)
        .connect_with(options.disable_statement_logging())
        .await
        .unwrap();
    sqlx::query("UPDATE openmis_control.installation SET active_family='openmis',mode='enabled',epoch=1 WHERE singleton").execute(&admin).await.unwrap();
    administrator.close().await;
    IsolatedStore {
        store,
        admin,
        installation,
    }
}
