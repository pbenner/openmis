//! Read-only native catalog integration for the adapter's actual write validator.
use openmis_compatibility::openbis_7_0::{
    access::AccessDirectory,
    behaviors::{ValidationRequest, normalize_value, validate_in},
};
use openmis_domain::metadata::{definitions::EntityKind, validation::Reason};
use serde_json::Value;
use sqlx::{
    ConnectOptions,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::{fs, path::PathBuf, str::FromStr};

fn input(name: &str) -> String {
    let path = PathBuf::from(std::env::var_os(name).expect("Explicit fixture evidence required"));
    assert!(path.is_absolute());
    fs::read_to_string(path).unwrap()
}

#[tokio::test]
async fn pinned_native_rule_is_enforced_by_the_complete_record_validator() {
    let evidence: Value = serde_json::from_str(&input("OPENMIS_BAM_NATIVE_OBSERVATIONS")).unwrap();
    assert_eq!(evidence["state"], "observed");
    assert_eq!(evidence["fixture_only"], true);
    assert_eq!(
        evidence["native_after"]["patch_id"],
        "openbis-7.0.0-openmis-null-array-history-1"
    );
    let options = PgConnectOptions::from_str(input("OPENMIS_BAM_READER_URL_FILE").trim())
        .unwrap()
        .disable_statement_logging();
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SET TRANSACTION READ ONLY")
        .execute(&mut *tx)
        .await
        .unwrap();
    let directory = AccessDirectory::new(pool.clone(), true);
    let actor: String =
        sqlx::query_scalar("SELECT id::text FROM persons WHERE user_id='fixture_admin'")
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    for case in evidence["observations"].as_array().unwrap() {
        let mut values = Default::default();
        for (key, code) in [("start", "START_DATE"), ("end", "END_DATE")] {
            if let Some(value) = case["input"][key].as_str() {
                std::collections::BTreeMap::insert(
                    &mut values,
                    code.into(),
                    normalize_value("TIMESTAMP", value).unwrap(),
                );
            }
        }
        let result = validate_in(
            &mut tx,
            &directory,
            ValidationRequest {
                actor: &actor,
                now,
                kind: EntityKind::Collection,
                type_code: evidence["checked_type"].as_str().unwrap(),
                values: &values,
                previous: None,
                supplied: None,
            },
        )
        .await;
        if case["native_error"].is_null() {
            assert!(result.is_ok(), "{}: {:?}", case["id"], result.err());
        } else {
            let error = result.unwrap_err();
            assert_eq!(error.reason, Reason::InvalidValue);
            assert_eq!(error.property.as_deref(), Some("END_DATE"));
        }
    }
    tx.rollback().await.unwrap();
}
