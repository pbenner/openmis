//! Read-only native impact checks against independent native API observations.
use openmis_compatibility::openbis_7_0::model_inspection::inspect_in;
use openmis_domain::metadata::preview::*;
use serde_json::{Value, json};
use sqlx::{
    ConnectOptions,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::{fs, path::PathBuf, str::FromStr};
fn input(name: &str) -> String {
    let path =
        PathBuf::from(std::env::var_os(name).expect("Explicit native model fixture required"));
    assert!(path.is_absolute());
    fs::read_to_string(path).unwrap()
}
#[tokio::test]
async fn native_counts_block_invalidating_existing_values_without_writing_anything() {
    let evidence: Value =
        serde_json::from_str(&input("OPENMIS_NATIVE_MODEL_OBSERVATIONS")).unwrap();
    assert_eq!(evidence["state"], "observed");
    assert_eq!(
        evidence["native_after"]["patch_id"],
        "openbis-7.0.0-openmis-null-array-history-1"
    );
    let prefix = evidence["namespace"].as_str().unwrap();
    let options = PgConnectOptions::from_str(input("OPENMIS_BAM_READER_URL_FILE").trim())
        .unwrap()
        .disable_statement_logging();
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
        .execute(&mut *tx)
        .await
        .unwrap();
    let target = TargetDefinition {
        key: DefinitionKey {
            kind: DefinitionKind::Assignment,
            code: format!("{prefix}_Z"),
            owner: Some(format!("object:{prefix}")),
        },
        native: json!({"required":false,"visible_in_edit":true,"section":"Source section","ordinal":null,"unique":null,"internal":null,"dynamic_behavior":null,"show_raw_value":true}),
        constraints: Constraints {
            datatype: Some("INTEGER".into()),
            multiple: Some(false),
            ..Constraints::default()
        },
    };
    let current = inspect_in(
        &mut tx,
        std::slice::from_ref(&target),
        &[],
        64 * 1024 * 1024,
    )
    .await
    .unwrap();
    assert!(current.revision.starts_with("native-model:"));
    assert_eq!(current.observations.len(), 1);
    assert_eq!(
        current.observations[0].records.to_string(),
        evidence["impact_counts"][0]["records"]
    );
    assert_eq!(current.observations[0].values_present, 2);
    assert_eq!(
        current.observations[0].missing_required.to_string(),
        evidence["impact_counts"][0]["missing_required"]
    );
    assert_eq!(current.observations[0].current.as_ref(), Some(&target));
    assert!(
        assess(
            &current.revision,
            std::slice::from_ref(&target),
            &[],
            &current
        )
        .unwrap()
        .no_op()
    );
    let mut required = target.clone();
    required.native["required"] = true.into();
    required.constraints.required = true;
    let current = inspect_in(
        &mut tx,
        std::slice::from_ref(&required),
        &[],
        64 * 1024 * 1024,
    )
    .await
    .unwrap();
    let preview = assess(&current.revision, &[required], &[], &current).unwrap();
    assert!(!preview.can_apply());
    assert!(
        preview
            .blockers
            .iter()
            .any(|b| b.code == BlockerCode::MissingRequiredValues)
    );
    let removed = inspect_in(
        &mut tx,
        &[],
        std::slice::from_ref(&target.key),
        64 * 1024 * 1024,
    )
    .await
    .unwrap();
    assert!(
        !assess(
            &removed.revision,
            &[],
            std::slice::from_ref(&target.key),
            &removed
        )
        .unwrap()
        .can_apply()
    );
    let again = inspect_in(
        &mut tx,
        std::slice::from_ref(&target),
        &[],
        64 * 1024 * 1024,
    )
    .await
    .unwrap();
    assert_eq!(again.revision, current.revision);
    let mut unique = target.clone();
    unique.native["unique"] = true.into();
    let duplicates = inspect_in(
        &mut tx,
        std::slice::from_ref(&unique),
        &[],
        64 * 1024 * 1024,
    )
    .await
    .unwrap();
    assert_eq!(duplicates.observations[0].invalid_values, 2);
    assert!(
        !assess(&duplicates.revision, &[unique], &[], &duplicates)
            .unwrap()
            .can_apply()
    );
    let vocabulary = DefinitionKey {
        kind: DefinitionKind::Vocabulary,
        code: prefix.into(),
        owner: None,
    };
    let referenced = inspect_in(
        &mut tx,
        &[],
        std::slice::from_ref(&vocabulary),
        64 * 1024 * 1024,
    )
    .await
    .unwrap();
    assert!(referenced.observations[0].dependent_references >= 3);
    assert!(
        !assess(&referenced.revision, &[], &[vocabulary], &referenced)
            .unwrap()
            .can_apply()
    );
    let term = DefinitionKey {
        kind: DefinitionKind::Term,
        code: "M".into(),
        owner: Some(prefix.into()),
    };
    let unused = inspect_in(&mut tx, &[], std::slice::from_ref(&term), 64 * 1024 * 1024)
        .await
        .unwrap();
    assert!(
        assess(&unused.revision, &[], &[term], &unused)
            .unwrap()
            .can_apply()
    );
    let mut demoted = unused.observations[0].current.clone().unwrap();
    assert_eq!(demoted.native["official"], true);
    demoted.native["official"] = false.into();
    let blocked = inspect_in(
        &mut tx,
        std::slice::from_ref(&demoted),
        &[],
        64 * 1024 * 1024,
    )
    .await
    .unwrap();
    assert!(
        !assess(&blocked.revision, &[demoted], &[], &blocked)
            .unwrap()
            .can_apply()
    );
    tx.rollback().await.unwrap();
    use openmis_compatibility::openbis_7_0::{
        access::AccessDirectory, model_inspection::ModelInspector,
    };
    let directory = AccessDirectory::new(pool.clone(), true);
    let actor = directory
        .by_name("fixture_admin")
        .await
        .unwrap()
        .unwrap()
        .identity
        .id;
    let inspector = ModelInspector::new(
        pool.clone(),
        directory.clone(),
        Boundary(false),
        64 * 1024 * 1024,
        std::time::Duration::from_secs(30),
    )
    .unwrap();
    inspector.authorize(&actor).await.unwrap();
    let observer = directory
        .by_name("fixture_observer")
        .await
        .unwrap()
        .unwrap()
        .identity
        .id;
    assert!(
        inspector
            .inspect(&observer, std::slice::from_ref(&target), &[])
            .await
            .is_err()
    );
    assert!(
        inspector
            .inspect("missing-principal", std::slice::from_ref(&target), &[])
            .await
            .is_err()
    );
    assert_eq!(
        inspector
            .inspect(&actor, std::slice::from_ref(&target), &[])
            .await
            .unwrap()
            .revision,
        again.revision
    );
    let rejected = ModelInspector::new(
        pool.clone(),
        directory,
        Boundary(true),
        64 * 1024 * 1024,
        std::time::Duration::from_secs(30),
    )
    .unwrap();
    assert!(rejected.inspect(&actor, &[target], &[]).await.is_err());
    pool.close().await;
}

/// Controlled publication port; these tests exercise real native authorization
/// and data, not an actual handover/publication cycle (covered by T079).
struct Boundary(bool);
impl openmis_compatibility::openbis_7_0::records::ReadBarrier for Boundary {
    type Permit = Vec<String>;
    async fn enter(
        &self,
        resources: Vec<String>,
    ) -> Result<Self::Permit, openmis_compatibility::openbis_7_0::records::ReadError> {
        assert!(resources.contains(&"native:access".into()));
        if resources.len() > 1 {
            for r in [
                "native:definitions",
                "records:objects",
                "records:collections",
                "records:datasets",
            ] {
                assert!(resources.contains(&r.into()));
            }
        }
        Ok(resources)
    }
    fn revision<'a>(&self, _permit: &'a Self::Permit) -> &'a str {
        "fixture"
    }
    fn cursor_revision<'a>(&self, _permit: &'a Self::Permit) -> &'a str {
        "fixture"
    }
    fn record_revision(
        &self,
        _permit: &Self::Permit,
        _resources: &[String],
    ) -> Result<String, openmis_compatibility::openbis_7_0::records::ReadError> {
        Ok("fixture".into())
    }
    async fn finish(
        &self,
        _permit: Self::Permit,
    ) -> Result<(), openmis_compatibility::openbis_7_0::records::ReadError> {
        if self.0 {
            Err(openmis_compatibility::openbis_7_0::records::ReadError::Unavailable)
        } else {
            Ok(())
        }
    }
}
