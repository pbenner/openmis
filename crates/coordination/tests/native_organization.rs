//! Committed Rust writes against private copies of the real native schema/data.
//! The Java baseline still targets the originals; this is not handover acceptance.
#[path = "support/native_creation.rs"]
mod creation_support;
#[path = "support/native_history.rs"]
mod history_support;
#[path = "support/isolated.rs"]
mod isolated;
#[path = "support/native_lifecycle.rs"]
mod lifecycle_support;
#[path = "support/native_movement.rs"]
mod movement_support;
#[path = "support/native_project_movement.rs"]
mod project_movement_support;
#[path = "support/native_relations.rs"]
mod relation_support;
#[path = "support/native_research.rs"]
mod research_support;
#[path = "support/native_organization.rs"]
mod support;
use openmis_compatibility::openbis_7_0::{
    access::AccessDirectory,
    mutations::{MutationError, OrganizationCommand},
    records::{CanonicalRecord, ReadError, RecordKind},
};
use openmis_coordination::{
    coordinator::{Coordinator, CoordinatorError, CoordinatorLimits, Execution},
    operation::{OperationLimits, OperationState},
    participant::{PgInventory, PgParticipantSettings},
    publication::{Publication, ReadLimits},
    storage_participant::StorageInventory,
};
use serde_json::json;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use support::*;

#[tokio::test]
async fn native_organization_writes_prepare_publish_replay_and_enforce_locked_preconditions() {
    let db = isolated::create().await;
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let code = format!("OM_RUST_{}", db.installation.replace('-', "_")).to_ascii_uppercase();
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
        .map(|(setting, version)| (setting.database.clone(), version))
        .collect();
    let manifest = json!({"release":"7.0.0","native_copy_test":true,"database_versions":versions});
    sqlx::query("UPDATE openmis_control.installation SET release_manifest=$1 WHERE singleton")
        .bind(manifest)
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
    let command = OrganizationCommand::CreateSpace {
        code: code.to_lowercase(),
        description: Some("probe space".into()),
    };
    let input = request(&actor, &format!("space-{unique}"), &command);
    let verifier = Verifier {
        pool: native.clone(),
        code: code.clone(),
        kind: RecordKind::Spaces,
        description: Some("probe space".into()),
        actor: actor.clone(),
    };
    let Execution::Resolved(proof) = coordinator
        .execute(
            input.clone(),
            Adapter::new(&native, &publication, &actor, command.clone()),
            &verifier,
        )
        .await
        .unwrap()
    else {
        panic!("Native creation must resolve");
    };
    assert!(
        matches!(
            reader(&native, &publication)
                .detail(&actor, 0, RecordKind::Spaces, &code)
                .await,
            Err(ReadError::Unavailable)
        ),
        "Unpublished native rows must remain unavailable"
    );
    let completed = publication.publish(proof).await.unwrap();
    assert_eq!(completed.state, OperationState::Completed);
    let Execution::Replay(replay) = coordinator
        .execute(
            input,
            Adapter::new(&native, &publication, &actor, command),
            &verifier,
        )
        .await
        .unwrap()
    else {
        panic!("Same request must replay before duplicate validation");
    };
    assert_eq!(replay.id, completed.id);
    let native_space = reader(&native, &publication)
        .detail(&actor, 0, RecordKind::Spaces, &code)
        .await
        .unwrap();
    let original_time = match &native_space {
        CanonicalRecord::Space(s) => s.entity.created.at_unix_micros,
        _ => unreachable!(),
    };
    assert_eq!(
        completed.result_identity.as_ref().unwrap()["revision"]
            .as_str()
            .unwrap(),
        native_space.revision(),
        "A prospective native result must match the subsequently published revision"
    );
    let update = OrganizationCommand::UpdateSpace {
        id: code.clone(),
        description: None,
        expected_revision: native_space.revision().into(),
    };
    let verifier = Verifier {
        description: None,
        ..verifier
    };
    let Execution::Resolved(proof) = coordinator
        .execute(
            request(&actor, &format!("space-update-{unique}"), &update),
            Adapter::new(&native, &publication, &actor, update.clone()),
            &verifier,
        )
        .await
        .unwrap()
    else {
        panic!("Space update must resolve");
    };
    publication.publish(proof).await.unwrap();
    let changed = reader(&native, &publication)
        .detail(&actor, 0, RecordKind::Spaces, &code)
        .await
        .unwrap();
    assert_ne!(changed.revision(), native_space.revision());
    match changed {
        CanonicalRecord::Space(s) => assert!(s.entity.created.at_unix_micros > original_time),
        _ => unreachable!(),
    };
    assert!(matches!(
        coordinator
            .execute(
                request(&actor, &format!("stale-{unique}"), &update),
                Adapter::new(&native, &publication, &actor, update),
                &verifier
            )
            .await,
        Err(CoordinatorError::Precondition)
    ));

    let observer = directory
        .by_name("fixture_observer")
        .await
        .unwrap()
        .unwrap()
        .identity
        .id;
    let mut held = native.begin().await.unwrap();
    sqlx::query("SELECT id FROM spaces WHERE code=$1 FOR UPDATE")
        .bind(&code)
        .execute(&mut *held)
        .await
        .unwrap();
    let mut denied = native.begin().await.unwrap();
    let attempt = writer(&native, &publication)
        .validate_in(
            &mut denied,
            &observer,
            OrganizationCommand::UpdateSpace {
                id: code.clone(),
                description: Some("denied".into()),
                expected_revision: "untrusted".into(),
            },
        )
        .await;
    assert!(
        matches!(attempt, Err(MutationError::NotFound)),
        "Hidden locked records must not reveal contention"
    );
    denied.rollback().await.unwrap();
    held.rollback().await.unwrap();

    let project_code = format!("PROJECT_{unique}");
    let create = OrganizationCommand::CreateProject {
        code: project_code.to_lowercase(),
        space: code.clone(),
        description: Some("probe project".into()),
    };
    let verifier = Verifier {
        pool: native.clone(),
        code: project_code,
        kind: RecordKind::Projects,
        description: Some("probe project".into()),
        actor: actor.clone(),
    };
    let Execution::Resolved(proof) = coordinator
        .execute(
            request(&actor, &format!("project-{unique}"), &create),
            Adapter::new(&native, &publication, &actor, create),
            &verifier,
        )
        .await
        .unwrap()
    else {
        panic!("Project creation must resolve");
    };
    let receipt = publication.publish(proof).await.unwrap();
    let identity: serde_json::Value =
        serde_json::from_str(receipt.result_body.as_ref().unwrap()).unwrap();
    let id = identity["id"].as_str().unwrap();
    let first = reader(&native, &publication)
        .detail(&actor, 0, RecordKind::Projects, id)
        .await
        .unwrap();
    match &first {
        CanonicalRecord::Project(p) => {
            assert_eq!(p.entity.version, Some(0));
            assert_eq!(p.entity.modified.actor_id.as_deref(), Some(actor.as_str()));
            assert_eq!(
                p.entity.modified.at_unix_micros,
                Some(p.entity.created.at_unix_micros)
            );
        }
        _ => unreachable!(),
    }
    for (index, description, expected_version) in [
        (0, Some("updated project".to_owned()), 1),
        (1, Some("updated project".to_owned()), 1),
        (2, None, 2),
    ] {
        let current = reader(&native, &publication)
            .detail(&actor, 0, RecordKind::Projects, id)
            .await
            .unwrap();
        let update = OrganizationCommand::UpdateProject {
            id: id.into(),
            description: Some(description.clone()),
            space: None,
            expected_revision: current.revision().into(),
        };
        let verifier = Verifier {
            description,
            ..Verifier {
                pool: native.clone(),
                code: verifier.code.clone(),
                kind: RecordKind::Projects,
                description: None,
                actor: actor.clone(),
            }
        };
        let Execution::Resolved(proof) = coordinator
            .execute(
                request(&actor, &format!("project-update-{unique}-{index}"), &update),
                Adapter::new(&native, &publication, &actor, update),
                &verifier,
            )
            .await
            .unwrap()
        else {
            panic!("Project update must resolve");
        };
        publication.publish(proof).await.unwrap();
        let after = reader(&native, &publication)
            .detail(&actor, 0, RecordKind::Projects, id)
            .await
            .unwrap();
        match after {
            CanonicalRecord::Project(p) => assert_eq!(p.entity.version, Some(expected_version)),
            _ => unreachable!(),
        }
    }
    let command = OrganizationCommand::CreateSpace {
        code: format!("ABORT_{unique}"),
        description: None,
    };
    let mut adapter = Adapter::new(&native, &publication, &actor, command.clone());
    adapter.expire_before_prepare = true;
    let verifier = Verifier {
        pool: native.clone(),
        code: format!("ABORT_{unique}"),
        kind: RecordKind::Spaces,
        description: None,
        actor: actor.clone(),
    };
    let Execution::Resolved(proof) = coordinator
        .execute(
            request(&actor, &format!("abort-{unique}"), &command),
            adapter,
            &verifier,
        )
        .await
        .unwrap()
    else {
        panic!("Permission rejection must resolve its abort");
    };
    assert_eq!(
        publication.publish(proof).await.unwrap().state,
        OperationState::Failed
    );
    assert!(
        directory
            .current(&actor)
            .await
            .unwrap()
            .unwrap()
            .identity
            .expires_at
            .is_none()
    );
    let mut tx = native.begin().await.unwrap();
    sqlx::query("SAVEPOINT before_validation")
        .execute(&mut *tx)
        .await
        .unwrap();
    let mut plan = writer(&native, &publication)
        .validate_in(&mut tx, &actor, command)
        .await
        .unwrap();
    sqlx::query("ROLLBACK TO SAVEPOINT before_validation")
        .execute(&mut *tx)
        .await
        .unwrap();
    assert_eq!(plan.apply_in(&mut tx).await, Err(MutationError::Changed));
    tx.rollback().await.unwrap();
    // Fixture-only setup in the copied database: allow the existing scoped user
    // to create a new space, then verify the native automatic creator grant.
    sqlx::query("INSERT INTO role_assignments(id,role_code,space_id,pers_id_grantee,pers_id_registerer) SELECT nextval('role_assignment_id_seq'),'ADMIN',id,$1,$2 FROM spaces s WHERE code='OM_FIXTURE' AND NOT EXISTS(SELECT 1 FROM role_assignments r WHERE r.space_id=s.id AND r.pers_id_grantee=$1 AND r.role_code='ADMIN')")
        .bind(observer.parse::<i64>().unwrap()).bind(actor.parse::<i64>().unwrap()).execute(&native).await.unwrap();
    let granted_code = format!("GRANTED_{unique}");
    let command = OrganizationCommand::CreateSpace {
        code: granted_code.clone(),
        description: None,
    };
    let verifier = Verifier {
        pool: native.clone(),
        code: granted_code.clone(),
        kind: RecordKind::Spaces,
        description: None,
        actor: observer.clone(),
    };
    let Execution::Resolved(proof) = coordinator
        .execute(
            request(&observer, &format!("grant-{unique}"), &command),
            Adapter::new(&native, &publication, &observer, command),
            &verifier,
        )
        .await
        .unwrap()
    else {
        panic!("Scoped space creation must persist the native creator grant");
    };
    publication.publish(proof).await.unwrap();
    let granted:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM role_assignments r JOIN spaces s ON s.id=r.space_id WHERE s.code=$1 AND r.role_code='ADMIN' AND r.pers_id_grantee::text=$2 AND r.pers_id_registerer::text=$2)")
        .bind(&granted_code).bind(&observer).fetch_one(&native).await.unwrap();
    assert!(granted);
    assert!(
        reader(&native, &publication)
            .detail(&observer, 0, RecordKind::Spaces, &granted_code)
            .await
            .is_ok()
    );

    research_support::run(&coordinator, &publication, &native, &actor, unique).await;
    let (object, dataset) = Box::pin(creation_support::run(
        &coordinator,
        &publication,
        &native,
        &actor,
        unique,
    ))
    .await;
    Box::pin(relation_support::run(
        &coordinator,
        &publication,
        &native,
        &actor,
        unique,
        &object,
        &dataset,
    ))
    .await;

    Box::pin(lifecycle_support::run(
        &coordinator,
        &publication,
        &native,
        &actor,
        unique,
        &object,
        &dataset,
    ))
    .await;

    let remaining: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_prepared_xacts WHERE database=current_database()",
    )
    .fetch_one(&native)
    .await
    .unwrap();
    assert_eq!(
        remaining, 0,
        "No prepared native mutation may be stranded by these successful/aborted cases"
    );
    native.close().await;
    db.admin.close().await;
    db.store.close().await;
}
