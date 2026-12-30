//! Full pinned bundle against an independently provisioned native database.
//! Missing institutional vocabularies remain blockers, never synthetic terms.
use openmis_compatibility::openbis_7_0::{
    access::AccessDirectory,
    model_inspection::{ModelInspector, revision_in},
    model_projection::{SourceSemantics, project},
    records::{ReadBarrier, ReadError},
};
use openmis_domain::metadata::preview::assess;
use sqlx::{
    ConnectOptions,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::{fs, path::PathBuf, str::FromStr, time::Duration};
fn input(name: &str) -> String {
    let p =
        PathBuf::from(std::env::var_os(name).expect("Explicit full BAM/native fixture required"));
    assert!(p.is_absolute());
    fs::read_to_string(p).unwrap()
}
struct Boundary;
impl ReadBarrier for Boundary {
    type Permit = ();
    async fn enter(&self, resources: Vec<String>) -> Result<(), ReadError> {
        assert!(resources.contains(&"native:access".into()));
        Ok(())
    }
    fn revision<'a>(&self, _p: &'a ()) -> &'a str {
        "fixture"
    }
    fn cursor_revision<'a>(&self, _p: &'a ()) -> &'a str {
        "fixture"
    }
    fn record_revision(&self, _p: &(), _resources: &[String]) -> Result<String, ReadError> {
        Ok("fixture".into())
    }
    async fn finish(&self, _p: ()) -> Result<(), ReadError> {
        Ok(())
    }
}
#[tokio::test]
async fn full_bam_preview_preserves_unresolved_native_dependencies_as_blockers() {
    let b = openmis_server::model_bundle::parse(&input("OPENMIS_BAM_PREPARED_BUNDLE")).unwrap();
    let desired = project(&b, SourceSemantics::BamV0).unwrap();
    assert_eq!(desired.len(), 11996);
    let options = PgConnectOptions::from_str(input("OPENMIS_BAM_READER_URL_FILE").trim())
        .unwrap()
        .disable_statement_logging();
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
        .unwrap();
    let access = AccessDirectory::new(pool.clone(), true);
    let actor = access
        .by_name("fixture_admin")
        .await
        .unwrap()
        .unwrap()
        .identity
        .id;
    let reader = ModelInspector::new(
        pool.clone(),
        access,
        Boundary,
        64 * 1024 * 1024,
        Duration::from_secs(60),
    )
    .unwrap();
    let current = reader.inspect(&actor, &desired, &[]).await.unwrap();
    assert_eq!(current.observations.len(), 11996);
    let assessment = assess(&current.revision, &desired, &[], &current).unwrap();
    assert!(!assessment.can_apply());
    for code in [
        "BAM_FLOOR",
        "BAM_HOUSE",
        "BAM_LOCATION",
        "BAM_LOCATION_COMPLETE",
        "BAM_OE",
        "BAM_ROOM",
        "PERSON_STATUS",
    ] {
        assert!(
            assessment.blockers.iter().any(|b| b
                .message
                .contains(&format!("definition {code} is unavailable"))),
            "{code}"
        );
    }
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
        .execute(&mut *tx)
        .await
        .unwrap();
    assert_eq!(
        revision_in(&mut tx, 64 * 1024 * 1024).await.unwrap(),
        current.revision
    );
    tx.rollback().await.unwrap();
    pool.close().await;
}
