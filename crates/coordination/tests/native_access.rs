//! Access writes against isolated copies of the pinned native schema, through
//! real PREPARE/COMMIT and publication. Java handback is a separate acceptance gate.
#[path = "support/isolated.rs"]
mod isolated;
#[path = "support/native_access.rs"]
mod support;
use openmis_compatibility::openbis_7_0::{
    access::AccessDirectory,
    access_mutations::{
        AccessCommand as Command, AccessKind as Kind, AccessScope, AccessSubject, AccessWriter,
        get_in,
    },
    mutations::MutationError,
};
use openmis_coordination::{
    coordinator::{Coordinator, CoordinatorLimits},
    operation::OperationLimits,
    participant::{PgInventory, PgParticipantSettings},
    publication::{Publication, ReadLimits},
    storage_participant::StorageInventory,
};
use serde_json::json;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use support::*;

#[tokio::test]
async fn access_writes_preserve_native_attribution_and_recheck_permissions() {
    let db = isolated::create().await;
    assert!(db.installation.starts_with("storage-control-"));
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let settings: Vec<_> = ["MAIN", "MESSAGES", "PATHINFO"]
        .into_iter()
        .map(|suffix| {
            let get = |key| {
                std::env::var(format!("OPENMIS_NATIVE_{suffix}_{key}"))
                    .expect("Explicit isolated native copy required")
            };
            PgParticipantSettings {
                resource: format!("native-{}", suffix.to_lowercase()),
                database_url: get("URL"),
                database: get("DATABASE"),
                role: get("ROLE"),
                system_identifier: get("SYSTEM_IDENTIFIER"),
                prepare_budget: 56,
                max_connections: 4,
                statement_timeout_seconds: 5,
            }
        })
        .collect();
    let native = pool(&settings[0].database_url).await;
    let versions: std::collections::BTreeMap<_, _> = settings
        .iter()
        .zip(["213", "001", "010"])
        .map(|(s, v)| (s.database.clone(), v))
        .collect();
    sqlx::query("UPDATE openmis_control.installation SET release_manifest=$1 WHERE singleton")
        .bind(json!({"release":"7.0.0","native_copy_test":true,"database_versions":versions}))
        .execute(&db.admin)
        .await
        .unwrap();
    let coordinator = Coordinator::open(
        db.store.clone(),
        1,
        PgInventory::connect(settings).await.unwrap(),
        StorageInventory::open(db.store.clone(), vec![], None)
            .await
            .unwrap(),
        CoordinatorLimits {
            operations: OperationLimits {
                max_pending: 64,
                max_request_bytes: 8192,
                max_targets: 64,
            },
            max_active: 4,
            max_result_bytes: 8192,
        },
        None,
    )
    .await
    .unwrap();
    let publication = Publication::new(
        db.store.clone(),
        ReadLimits {
            max_resources: 1024,
            max_response_bytes: 8_388_608,
            max_active_reads: 8,
            max_wait: Duration::ZERO,
            poll_interval: Duration::from_millis(10),
            deadline: Duration::from_secs(3),
        },
    )
    .unwrap();
    let directory = AccessDirectory::new(native.clone(), true);
    let actor = directory
        .by_name("fixture_admin")
        .await
        .unwrap()
        .unwrap()
        .identity
        .id;
    let observer = directory
        .by_name("fixture_observer")
        .await
        .unwrap()
        .unwrap()
        .identity
        .id;
    let run = Runner {
        coordinator: &coordinator,
        publication: &publication,
        pool: &native,
        actor: &actor,
        unique,
    };
    let person = run
        .execute(
            "person",
            Command::CreateIdentity {
                user_name: format!("access_{unique}"),
                display_name: "Åda Example".into(),
                email: Some("ada@example.test".into()),
            },
        )
        .await;
    assert!(
        directory
            .current(&person.id)
            .await
            .unwrap()
            .unwrap()
            .grants
            .is_empty(),
        "Provisioning must never grant implicit privileges"
    );
    let attribution: (String, bool) =
        sqlx::query_as("SELECT pers_id_registerer::text,is_active FROM persons WHERE id::text=$1")
            .bind(&person.id)
            .fetch_one(&native)
            .await
            .unwrap();
    assert_eq!(attribution, (actor.clone(), true));
    let group = run
        .execute(
            "group",
            Command::CreateGroup {
                code: format!("ACCESS_{unique}"),
                description: Some("created".into()),
            },
        )
        .await;
    let updated = run
        .execute(
            "group-update",
            Command::UpdateGroup {
                id: group.id.clone(),
                description: "changed".into(),
                expected_revision: group.revision.clone(),
            },
        )
        .await;
    let mut tx = native.begin().await.unwrap();
    let writer = AccessWriter::new(directory.clone());
    let sequence_before: (i64, bool) =
        sqlx::query_as("SELECT last_value,is_called FROM role_assignment_id_seq")
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    assert!(matches!(
        writer
            .validate_in(
                &mut tx,
                &actor,
                Command::CreateGrant {
                    subject: AccessSubject::Identity(person.id.clone()),
                    role: openmis_domain::authorization::Role::Disabled,
                    scope: AccessScope::Instance
                }
            )
            .await,
        Err(MutationError::Invalid)
    ));
    let sequence_after: (i64, bool) =
        sqlx::query_as("SELECT last_value,is_called FROM role_assignment_id_seq")
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    assert_eq!(
        sequence_before, sequence_after,
        "A DTO-only role must fail before native allocation"
    );
    assert!(matches!(
        writer
            .validate_in(
                &mut tx,
                &actor,
                Command::UpdateGroup {
                    id: group.id.clone(),
                    description: "stale".into(),
                    expected_revision: group.revision.clone()
                }
            )
            .await,
        Err(MutationError::Precondition)
    ));
    tx.rollback().await.unwrap();
    let membership = run
        .execute(
            "membership",
            Command::CreateMembership {
                group_id: group.id.clone(),
                identity_id: person.id.clone(),
            },
        )
        .await;
    let grant = run
        .execute(
            "grant",
            Command::CreateGrant {
                subject: AccessSubject::Group(group.id.clone()),
                role: openmis_domain::authorization::Role::Observer,
                scope: AccessScope::Instance,
            },
        )
        .await;
    assert_eq!(
        directory
            .current(&person.id)
            .await
            .unwrap()
            .unwrap()
            .grants
            .len(),
        1
    );
    let mut tx = native.begin().await.unwrap();
    let before_delete = get_in(&mut tx, Kind::Group, &group.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        updated.revision, before_delete.revision,
        "Membership/grant edits do not rewrite native group profile history"
    );
    tx.rollback().await.unwrap();
    for denied in [
        Command::CreateGroup {
            code: format!("DENIED_{unique}"),
            description: None,
        },
        Command::CreateGrant {
            subject: AccessSubject::Identity(observer.clone()),
            role: openmis_domain::authorization::Role::Admin,
            scope: AccessScope::Instance,
        },
    ] {
        let mut tx = native.begin().await.unwrap();
        assert!(matches!(
            writer.validate_in(&mut tx, &observer, denied).await,
            Err(MutationError::Forbidden)
        ));
        tx.rollback().await.unwrap();
    }
    let deactivated = run
        .execute(
            "deactivate",
            Command::UpdateIdentity {
                id: person.id.clone(),
                display_name: Some("Updated 名".into()),
                active: Some(false),
                email: Some(None),
                expected_revision: person.revision.clone(),
            },
        )
        .await;
    assert_eq!(deactivated.value["active"], false);
    assert_eq!(deactivated.value["display_name"], "Updated 名");
    assert!(deactivated.value["email"].is_null());
    let mut tx = native.begin().await.unwrap();
    assert!(matches!(
        writer
            .validate_in(
                &mut tx,
                &person.id,
                Command::CreateGroup {
                    code: "INACTIVE".into(),
                    description: None
                }
            )
            .await,
        Err(MutationError::Forbidden)
    ));
    tx.rollback().await.unwrap();
    run.delete("membership-delete", membership).await;
    assert!(
        directory
            .current(&person.id)
            .await
            .unwrap()
            .unwrap()
            .grants
            .is_empty()
    );
    let scoped_admin = run
        .execute(
            "scoped-admin",
            Command::CreateGrant {
                subject: AccessSubject::Identity(observer.clone()),
                role: openmis_domain::authorization::Role::Admin,
                scope: AccessScope::Space("OM_FIXTURE".into()),
            },
        )
        .await;
    let scoped = Runner {
        actor: &observer,
        ..run
    };
    let local_grant = scoped
        .execute(
            "scoped-grant",
            Command::CreateGrant {
                subject: AccessSubject::Identity(person.id.clone()),
                role: openmis_domain::authorization::Role::User,
                scope: AccessScope::Space("OM_FIXTURE".into()),
            },
        )
        .await;
    scoped.delete("scoped-grant-delete", local_grant).await;
    // Native permits a scoped administrator to revoke their own last admin
    // grant. The commit boundary must accept that exact planned post-state.
    scoped.delete("self-revoke", scoped_admin).await;
    let mut tx = native.begin().await.unwrap();
    assert!(matches!(
        writer
            .validate_in(
                &mut tx,
                &observer,
                Command::CreateGrant {
                    subject: AccessSubject::Identity(observer.clone()),
                    role: openmis_domain::authorization::Role::Admin,
                    scope: AccessScope::Space("OM_FIXTURE".into())
                }
            )
            .await,
        Err(MutationError::Forbidden)
    ));
    tx.rollback().await.unwrap();
    run.delete("grant-delete", grant).await;
    run.delete("group-delete", updated).await;
    let events:Vec<(String,String,String)> = sqlx::query_as("SELECT event_type::text,entity_type::text,pers_id_registerer::text FROM events WHERE entity_type='AUTHORIZATION_GROUP' AND identifiers=$1").bind(&group.id).fetch_all(&native).await.unwrap();
    assert_eq!(
        events,
        vec![(
            "DELETION".into(),
            "AUTHORIZATION_GROUP".into(),
            actor.clone()
        )],
        "Replay must not duplicate native deletion history"
    );
    run.delete("person-delete", deactivated).await;
    assert!(directory.current(&person.id).await.unwrap().is_none());
    let mut tx = native.begin().await.unwrap();
    sqlx::query("SAVEPOINT before_plan")
        .execute(&mut *tx)
        .await
        .unwrap();
    let mut plan = writer
        .validate_in(
            &mut tx,
            &actor,
            Command::CreateGroup {
                code: format!("ROLLBACK_{unique}"),
                description: None,
            },
        )
        .await
        .unwrap();
    sqlx::query("ROLLBACK TO SAVEPOINT before_plan")
        .execute(&mut *tx)
        .await
        .unwrap();
    assert_eq!(plan.apply_in(&mut tx).await, Err(MutationError::Changed));
    tx.rollback().await.unwrap();
    let mut tx = native.begin().await.unwrap();
    let mut plan = writer
        .validate_in(
            &mut tx,
            &actor,
            Command::CreateGroup {
                code: format!("RECHECK_{unique}"),
                description: None,
            },
        )
        .await
        .unwrap();
    plan.apply_in(&mut tx).await.unwrap();
    sqlx::query("UPDATE persons SET is_active=false WHERE id::text=$1")
        .bind(&actor)
        .execute(&mut *tx)
        .await
        .unwrap();
    assert_eq!(
        plan.recheck_in(&mut tx, &directory).await,
        Err(MutationError::Changed),
        "An unplanned access change before prepare must abort"
    );
    tx.rollback().await.unwrap();
    let remaining: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_prepared_xacts WHERE database=current_database()",
    )
    .fetch_one(&native)
    .await
    .unwrap();
    assert_eq!(remaining, 0);
    native.close().await;
    db.admin.close().await;
    db.store.close().await;
}
