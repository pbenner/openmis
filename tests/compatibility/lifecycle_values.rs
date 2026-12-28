//! Rollback-only checks against a restored native copy, never the Java baseline.
use openmis_compatibility::openbis_7_0::{
    access::AccessDirectory,
    behaviors::{ValidationRequest, normalize_value, validate_in},
    research::object_in,
};
use openmis_domain::{
    entities::values::ScalarValue,
    metadata::{definitions::EntityKind, validation::Reason},
};
use sqlx::{
    ConnectOptions,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::{collections::BTreeSet, str::FromStr};

#[tokio::test]
async fn untouched_trashed_references_survive_edits_but_explicit_values_are_rejected() {
    let url =
        std::env::var("OPENMIS_NATIVE_MAIN_URL").expect("Explicit restored native copy required");
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect_with(
            PgConnectOptions::from_str(&url)
                .unwrap()
                .disable_statement_logging(),
        )
        .await
        .unwrap();
    let directory = AccessDirectory::new(pool.clone(), true);
    let actor = directory
        .by_name("fixture_admin")
        .await
        .unwrap()
        .unwrap()
        .identity
        .id;
    let mut tx = pool.begin().await.unwrap();
    let id: String =
        sqlx::query_scalar("SELECT perm_id FROM samples_all WHERE code='OM1' FOR UPDATE NOWAIT")
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    let current = object_in(&mut tx, &id).await.unwrap().unwrap();
    let old = &current.entity.properties;
    let target = old["OM_FIXTURE_MULTI_SAMPLE"]
        .values
        .iter()
        .find(|v| !old["OM_FIXTURE_SAMPLE"].values.contains(v))
        .unwrap();
    let ScalarValue::Object(target) = target else {
        panic!("Native SAMPLE reference required")
    };
    let deletion: i64 = sqlx::query_scalar("INSERT INTO deletions(id,pers_id_registerer,reason) VALUES(nextval('deletion_id_seq'),$1,'rollback-only lifecycle validation') RETURNING id")
        .bind(actor.parse::<i64>().unwrap()).fetch_one(&mut *tx).await.unwrap();
    sqlx::query("UPDATE samples_all SET del_id=$1,orig_del=$1 WHERE perm_id=$2")
        .bind(deletion)
        .bind(target)
        .execute(&mut *tx)
        .await
        .unwrap();
    let none = BTreeSet::new();
    let explicit = BTreeSet::from(["OM_FIXTURE_MULTI_SAMPLE".into()]);
    let request = ValidationRequest {
        actor: &actor,
        now: 0,
        kind: EntityKind::Object,
        type_code: &current.entity.type_code,
        values: old,
        previous: Some((current.technical_id, old)),
        supplied: Some(&none),
    };
    assert!(validate_in(&mut tx, &directory, request).await.is_ok());
    let mut changed = old.clone();
    changed.insert(
        "OM_FIXTURE_VARCHAR".into(),
        normalize_value("VARCHAR", "unrelated edit").unwrap(),
    );
    let text_only = BTreeSet::from(["OM_FIXTURE_VARCHAR".into()]);
    assert!(
        validate_in(
            &mut tx,
            &directory,
            ValidationRequest {
                values: &changed,
                supplied: Some(&text_only),
                ..request
            }
        )
        .await
        .is_ok()
    );
    for supplied in [Some(&explicit), None] {
        let error = validate_in(
            &mut tx,
            &directory,
            ValidationRequest {
                supplied,
                ..request
            },
        )
        .await
        .unwrap_err();
        assert_eq!(error.reason, Reason::ReferenceUnavailable);
    }
    // Missing prior state cannot turn a new reference into an untouched value.
    changed.remove("OM_FIXTURE_UNIQUE");
    let error = validate_in(
        &mut tx,
        &directory,
        ValidationRequest {
            values: &changed,
            previous: None,
            supplied: Some(&none),
            ..request
        },
    )
    .await
    .unwrap_err();
    assert_eq!(error.reason, Reason::ReferenceUnavailable);
    // An incorrect patch membership set must not admit a changed reference.
    changed.get_mut("OM_FIXTURE_MULTI_SAMPLE").unwrap().values =
        vec![ScalarValue::Object(target.clone())];
    let error = validate_in(
        &mut tx,
        &directory,
        ValidationRequest {
            values: &changed,
            supplied: Some(&none),
            ..request
        },
    )
    .await
    .unwrap_err();
    assert_eq!(error.reason, Reason::ReferenceUnavailable);
    tx.rollback().await.unwrap();
    pool.close().await;
}
