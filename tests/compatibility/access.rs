//! Read-only differential inputs from T012's independently seeded native identities.
use openmis_compatibility::openbis_7_0::access::AccessDirectory;
use openmis_domain::authorization::{Action, Denial, Resource, Role, Scope};
use sqlx::{
    ConnectOptions,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::str::FromStr;

async fn directory() -> AccessDirectory {
    let url = std::env::var("OPENMIS_LEGACY_REJECTION_TEST_URL")
        .expect("Set explicit isolated native fixture URL");
    let options = PgConnectOptions::from_str(&url)
        .unwrap()
        .options([("default_transaction_read_only", "on")])
        .disable_statement_logging();
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect_with(options)
        .await
        .expect("Native fixture connection");
    AccessDirectory::new(pool, true)
}
#[tokio::test]
async fn native_direct_and_group_scopes_match_seeded_oracle_identities() {
    let directory = directory().await;
    let admin = directory.by_name("fixture_admin").await.unwrap().unwrap();
    let access = directory
        .current(&admin.identity.id)
        .await
        .unwrap()
        .unwrap();
    assert!(access.identity.active);
    assert!(
        access
            .grants
            .iter()
            .any(|g| g.role == Role::Admin && g.scope == Scope::Instance)
    );
    let observer = directory
        .by_name("fixture_observer")
        .await
        .unwrap()
        .unwrap();
    let access = directory
        .current(&observer.identity.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(access.grants.len(), 1);
    assert_eq!(access.grants[0].role, Role::Observer);
    assert!(matches!(&access.grants[0].scope,Scope::Space(id) if !id.is_empty()));
    assert_eq!(
        directory
            .by_name("fixture_observer")
            .await
            .unwrap()
            .unwrap()
            .revision,
        observer.revision
    );
}
#[tokio::test]
async fn unknown_identity_is_absent_and_never_implicitly_registered() {
    let directory = directory().await;
    for name in [
        "missing-openmis-user",
        "fixture_admin' OR true --",
        "FIXTURE_ADMIN",
    ] {
        assert!(directory.by_name(name).await.unwrap().is_none());
    }
    assert!(directory.current("not-a-number").await.unwrap().is_none());
    let system = directory.by_name("system").await.unwrap().unwrap();
    assert!(
        directory
            .current(&system.identity.id)
            .await
            .unwrap()
            .unwrap()
            .grants
            .is_empty()
    );
}

#[tokio::test]
async fn transaction_boundary_reloads_revoked_group_access_and_rollback_preserves_native_state() {
    use openmis_compatibility::openbis_7_0::access::AccessCheckError;
    let directory = directory().await;
    let observer = directory
        .by_name("fixture_observer")
        .await
        .unwrap()
        .unwrap();
    let before = directory
        .current(&observer.identity.id)
        .await
        .unwrap()
        .unwrap();
    let Scope::Space(space) = &before.grants[0].scope else {
        panic!("Expected seeded space grant");
    };
    let resource = Resource {
        space_id: Some(space.clone()),
        project_id: None,
        is_internal: false,
    };
    // Explicit isolated mutation-test connection. Only this transaction sees the
    // temporary membership deletion; rollback restores the original native rows.
    let url = std::env::var("OPENMIS_LEGACY_REJECTION_TEST_URL").unwrap();
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect(&url)
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    assert!(
        directory
            .authorize_in(
                &mut tx,
                &observer.identity.id,
                &[(Some(&resource), Action::Read)],
                0
            )
            .await
            .is_ok()
    );
    sqlx::query("DELETE FROM authorization_group_persons WHERE pers_id::text=$1")
        .bind(&observer.identity.id)
        .execute(&mut *tx)
        .await
        .unwrap();
    assert_eq!(
        directory
            .authorize_in(
                &mut tx,
                &observer.identity.id,
                &[(Some(&resource), Action::Read)],
                0
            )
            .await
            .unwrap_err(),
        AccessCheckError::Denied(Denial::NotFound)
    );
    tx.rollback().await.unwrap();
    let after = directory
        .current(&observer.identity.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(before.identity, after.identity);
    assert_eq!(before.grants, after.grants);
    pool.close().await;
}
