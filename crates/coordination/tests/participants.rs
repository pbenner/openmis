//! PostgreSQL 18 participant protocol in scratch fixture databases, never native
//! research tables. Real transactions establish prepare/resolve and decision behavior.
mod support;
use openmis_coordination::{
    decision::{DecisionError, DecisionInput},
    operation::{AdmissionEvidence, Outcome},
    participant::{ParticipantState, PgParticipant, PgParticipantSettings},
};
use serde_json::json;
use sqlx::{
    ConnectOptions,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use support::*;

fn setting(suffix: &str, key: &str) -> String {
    std::env::var(format!("OPENMIS_PARTICIPANT_{suffix}_{key}"))
        .expect("Explicit real participant fixture required")
}
async fn driver(suffix: &str, budget: u32) -> PgParticipant {
    PgParticipant::connect(settings(suffix, budget))
        .await
        .unwrap()
}
fn settings(suffix: &str, budget: u32) -> PgParticipantSettings {
    PgParticipantSettings {
        resource: format!("postgres-{suffix}"),
        database_url: setting(suffix, "URL"),
        database: setting(suffix, "DATABASE"),
        role: setting(suffix, "ROLE"),
        system_identifier: setting(suffix, "SYSTEM_IDENTIFIER"),
        prepare_budget: budget,
        max_connections: 4,
        statement_timeout_seconds: 10,
    }
}
async fn pool(suffix: &str) -> sqlx::PgPool {
    let options: PgConnectOptions = setting(suffix, "URL").parse().unwrap();
    PgPoolOptions::new()
        .max_connections(2)
        .connect_with(options.disable_statement_logging())
        .await
        .unwrap()
}
async fn seed(pool: &sqlx::PgPool, id: &str) {
    sqlx::query("INSERT INTO public.fixture_counter(id,amount) VALUES($1,0)")
        .bind(id)
        .execute(pool)
        .await
        .unwrap();
}
async fn amount(pool: &sqlx::PgPool, id: &str) -> i64 {
    sqlx::query_scalar("SELECT amount FROM public.fixture_counter WHERE id=$1")
        .bind(id)
        .fetch_one(pool)
        .await
        .unwrap()
}
fn decision(outcome: Outcome, id: &str) -> DecisionInput {
    DecisionInput {
        max_result_bytes: 1_048_576,
        outcome,
        result_body: if outcome == Outcome::Commit {
            Some(json!({"kind":"entity","value":{"id":id}}).to_string())
        } else {
            None
        },
        result_identity: if outcome == Outcome::Commit {
            Some(json!({"kind":"entity","id":id}))
        } else {
            None
        },
        error_code: if outcome == Outcome::Abort {
            Some("fixture_cancelled".into())
        } else {
            None
        },
    }
}

#[tokio::test]
async fn all_participants_prepare_before_an_ordinary_immutable_commit_decision() {
    let store = setup().await;
    let a = driver("A", 32).await;
    let b = driver("B", 32).await;
    let input = request();
    let id = input.principal.clone();
    let pa = pool("A").await;
    let pb = pool("B").await;
    seed(&pa, &id).await;
    seed(&pb, &id).await;
    let admissions = vec![a.admission().await.unwrap(), b.admission().await.unwrap()];
    let op = store
        .admit_operation(input, 1, limits(), || async {
            Ok(AdmissionEvidence {
                participants: admissions,
                ..evidence()
            })
        })
        .await
        .unwrap()
        .operation;
    let mut tickets = store.participants(&op.id, 1).await.unwrap();
    assert_eq!(tickets.len(), 2);
    let tb = tickets.pop().unwrap();
    let ta = tickets.pop().unwrap();
    let mut xa = a.begin(&store, ta).await.unwrap();
    sqlx::query("UPDATE public.fixture_counter SET amount=amount+1 WHERE id=$1")
        .bind(&id)
        .execute(xa.connection())
        .await
        .unwrap();
    xa.prepare().await.unwrap();
    assert_eq!(amount(&pa, &id).await, 0);
    assert_eq!(
        store
            .record_decision(&op.id, 1, decision(Outcome::Commit, &id))
            .await
            .unwrap_err(),
        DecisionError::NotPrepared
    );
    let mut xb = b.begin(&store, tb).await.unwrap();
    sqlx::query("UPDATE public.fixture_counter SET amount=amount+1 WHERE id=$1")
        .bind(&id)
        .execute(xb.connection())
        .await
        .unwrap();
    xb.prepare().await.unwrap();
    assert_eq!(amount(&pb, &id).await, 0);
    let committed = store
        .record_decision(&op.id, 1, decision(Outcome::Commit, &id))
        .await
        .unwrap();
    // The control decision is visible on a new connection while both native
    // databases still hide their prepared changes.
    let peer =
        openmis_coordination::control::ControlStore::connect(configuration("CONTROL_RUNTIME_TEST"))
            .await
            .unwrap();
    assert_eq!(
        peer.decision(&op.id).await.unwrap().unwrap().outcome,
        Outcome::Commit
    );
    drop(committed);
    let committed = peer.decision_permit(&op.id, 1).await.unwrap().unwrap();
    assert_eq!(amount(&pa, &id).await, 0);
    assert_eq!(amount(&pb, &id).await, 0);
    assert_eq!(
        store
            .record_decision(&op.id, 1, decision(Outcome::Abort, &id))
            .await
            .unwrap_err(),
        DecisionError::Conflict
    );
    for participant in store.participants(&op.id, 1).await.unwrap() {
        let driver = if participant.resource() == "postgres-A" {
            &a
        } else {
            &b
        };
        let (first, second) = tokio::join!(
            driver.resolve(&peer, &committed, &participant),
            driver.resolve(&peer, &committed, &participant)
        );
        first.unwrap();
        second.unwrap();
    }
    assert_eq!(amount(&pa, &id).await, 1);
    assert_eq!(amount(&pb, &id).await, 1);
    for participant in store.participants(&op.id, 1).await.unwrap() {
        assert_eq!(participant.state(), ParticipantState::Committed);
    }
    let admin = admin().await;
    assert!(
        sqlx::query("UPDATE openmis_control.decision SET outcome='abort' WHERE operation_id=$1")
            .bind(&op.id)
            .execute(&admin)
            .await
            .is_err()
    );
    assert!(
        sqlx::query("DELETE FROM openmis_control.decision WHERE operation_id=$1")
            .bind(&op.id)
            .execute(&admin)
            .await
            .is_err()
    );
    admin.close().await;
    pa.close().await;
    pb.close().await;
    peer.close().await;
    store.close().await;
}

#[tokio::test]
async fn abort_resolves_prepared_work_without_publishing_changes() {
    let store = setup().await;
    let a = driver("A", 32).await;
    let pa = pool("A").await;
    let input = request();
    let id = input.principal.clone();
    seed(&pa, &id).await;
    let admissions = vec![a.admission().await.unwrap()];
    let op = store
        .admit_operation(input, 1, limits(), || async {
            Ok(AdmissionEvidence {
                participants: admissions,
                ..evidence()
            })
        })
        .await
        .unwrap()
        .operation;
    let ticket = store.participants(&op.id, 1).await.unwrap().pop().unwrap();
    let mut tx = a.begin(&store, ticket).await.unwrap();
    sqlx::query("UPDATE public.fixture_counter SET amount=amount+1 WHERE id=$1")
        .bind(&id)
        .execute(tx.connection())
        .await
        .unwrap();
    tx.prepare().await.unwrap();
    let aborted = store
        .record_decision(&op.id, 1, decision(Outcome::Abort, &id))
        .await
        .unwrap();
    let participant = store.participants(&op.id, 1).await.unwrap().pop().unwrap();
    a.resolve(&store, &aborted, &participant).await.unwrap();
    assert_eq!(amount(&pa, &id).await, 0);
    assert_eq!(
        store.participants(&op.id, 1).await.unwrap()[0].state(),
        ParticipantState::Aborted
    );
    pa.close().await;
    store.close().await;
}

#[tokio::test]
async fn shared_cluster_capacity_rejects_the_whole_intent_before_acceptance() {
    let store = setup().await;
    let a = driver("A", 1).await;
    let b = driver("B", 1).await;
    let input = request();
    let admissions = vec![a.admission().await.unwrap(), b.admission().await.unwrap()];
    let result = store
        .admit_operation(input.clone(), 1, limits(), || async {
            Ok(AdmissionEvidence {
                participants: admissions,
                ..evidence()
            })
        })
        .await;
    assert_eq!(
        result.unwrap_err(),
        openmis_coordination::operation::OperationError::Capacity
    );
    assert!(
        store
            .lookup_operation_request(&input)
            .await
            .unwrap()
            .is_none()
    );
    store.close().await;
}

#[tokio::test]
async fn participant_identity_and_prepared_capacity_are_verified_before_use() {
    for (role, system_identifier, budget) in [
        (
            "wrong-role".to_owned(),
            setting("A", "SYSTEM_IDENTIFIER"),
            1,
        ),
        (setting("A", "ROLE"), "wrong-cluster".into(), 1),
        (setting("A", "ROLE"), setting("A", "SYSTEM_IDENTIFIER"), 0),
    ] {
        let result = PgParticipant::connect(PgParticipantSettings {
            resource: "postgres-A".into(),
            database_url: setting("A", "URL"),
            database: setting("A", "DATABASE"),
            role,
            system_identifier,
            prepare_budget: budget,
            max_connections: 2,
            statement_timeout_seconds: 10,
        })
        .await;
        assert!(result.is_err());
    }
}

#[tokio::test]
async fn missing_prepared_entry_does_not_mean_an_active_transaction_aborted() {
    use openmis_coordination::participant::ParticipantError;
    let store = setup().await;
    let a = driver("A", 32).await;
    let pa = pool("A").await;
    let input = request();
    let id = input.principal.clone();
    seed(&pa, &id).await;
    let admissions = vec![a.admission().await.unwrap()];
    let op = store
        .admit_operation(input, 1, limits(), || async {
            Ok(AdmissionEvidence {
                participants: admissions,
                ..evidence()
            })
        })
        .await
        .unwrap()
        .operation;
    let ticket = store.participants(&op.id, 1).await.unwrap().pop().unwrap();
    let mut tx = a.begin(&store, ticket).await.unwrap();
    sqlx::query("UPDATE public.fixture_counter SET amount=amount+1 WHERE id=$1")
        .bind(&id)
        .execute(tx.connection())
        .await
        .unwrap();
    let aborted = store
        .record_decision(&op.id, 1, decision(Outcome::Abort, &id))
        .await
        .unwrap();
    let participant = store.participants(&op.id, 1).await.unwrap().pop().unwrap();
    assert_eq!(
        a.resolve(&store, &aborted, &participant).await,
        Err(ParticipantError::UnknownOutcome)
    );
    assert_eq!(amount(&pa, &id).await, 0);
    drop(tx); // Closing an unprepared pool lease must roll back, never return it open.
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        match a.resolve(&store, &aborted, &participant).await {
            Ok(()) => break,
            Err(ParticipantError::UnknownOutcome) if tokio::time::Instant::now() < deadline => {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await
            }
            other => panic!("Dropped unprepared transaction did not resolve: {other:?}"),
        }
    }
    assert_eq!(amount(&pa, &id).await, 0);
    pa.close().await;
    store.close().await;
}

#[tokio::test]
async fn configured_inventory_rejects_aliases_and_inconsistent_cluster_budgets() {
    use openmis_coordination::participant::PgInventory;
    let inventory = PgInventory::connect(vec![settings("A", 32), settings("B", 32)])
        .await
        .unwrap();
    assert_eq!(
        inventory.resources().collect::<Vec<_>>(),
        ["postgres-A", "postgres-B"]
    );
    assert!(inventory.get("postgres-A").is_some());
    assert!(inventory.get("missing").is_none());
    let mut alias = settings("A", 32);
    alias.resource = "alias-of-A".into();
    assert!(
        PgInventory::connect(vec![settings("A", 32), alias])
            .await
            .is_err()
    );
    assert!(
        PgInventory::connect(vec![settings("A", 32), settings("B", 31)])
            .await
            .is_err()
    );
}

#[tokio::test]
async fn contradicting_native_outcome_preserves_the_commit_and_unresolved_evidence() {
    use openmis_coordination::{
        control::{ControlStore, DatabaseConfig, initialize},
        participant::ParticipantError,
    };
    // Keep an intentional integrity incident in a separate control database. Its
    // unresolved reservation must survive, without contaminating repeatable suites.
    let input = request();
    let id = input.principal.clone();
    let database = format!("incident_{}", id.replace('-', "_"));
    assert!(
        database
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_')
    );
    let options: PgConnectOptions = setting("A", "ADMIN_URL").parse().unwrap();
    let administrator = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(options.disable_statement_logging())
        .await
        .unwrap();
    let migration_role = std::env::var("OPENMIS_CONTROL_MIGRATION_TEST_ROLE").unwrap();
    assert_eq!(migration_role, "fixture_migrator");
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
        DatabaseConfig::new(
            endpoint.to_string(),
            database.clone(),
            std::env::var(format!("OPENMIS_{prefix}_ROLE")).unwrap(),
            4,
        )
        .unwrap()
    };
    let runtime = config("CONTROL_RUNTIME_TEST");
    initialize(&config("CONTROL_MIGRATION_TEST"), runtime.expected_role())
        .await
        .unwrap();
    let store = ControlStore::connect(runtime).await.unwrap();
    store
        .register_installation(
            "incident-fixture",
            json!({"release":"7.0.0","control_only_test":true}),
        )
        .await
        .unwrap();
    let mut endpoint =
        url::Url::parse(&std::env::var("OPENMIS_CONTROL_MIGRATION_TEST_URL").unwrap()).unwrap();
    endpoint.set_path(&database);
    let options: PgConnectOptions = endpoint.as_str().parse().unwrap();
    let control_admin = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(options.disable_statement_logging())
        .await
        .unwrap();
    sqlx::query("UPDATE openmis_control.installation SET active_family='openmis',mode='enabled',epoch=1 WHERE id='incident-fixture'")
        .execute(&control_admin).await.unwrap();
    let a = driver("A", 32).await;
    let pa = pool("A").await;
    seed(&pa, &id).await;
    let admission = a.admission().await.unwrap();
    let op = store
        .admit_operation(input, 1, limits(), || async {
            Ok(AdmissionEvidence {
                participants: vec![admission],
                ..evidence()
            })
        })
        .await
        .unwrap()
        .operation;
    let ticket = store.participants(&op.id, 1).await.unwrap().pop().unwrap();
    let mut tx = a.begin(&store, ticket).await.unwrap();
    sqlx::query("UPDATE public.fixture_counter SET amount=amount+1 WHERE id=$1")
        .bind(&id)
        .execute(tx.connection())
        .await
        .unwrap();
    tx.prepare().await.unwrap();
    let committed = store
        .record_decision(&op.id, 1, decision(Outcome::Commit, &id))
        .await
        .unwrap();
    let participant = store.participants(&op.id, 1).await.unwrap().pop().unwrap();
    let gid = participant.transaction_id();
    assert!(
        gid.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b':' | b'-' | b'_'))
    );
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!("ROLLBACK PREPARED '{gid}'")))
        .execute(&administrator)
        .await
        .unwrap();
    assert_eq!(
        a.resolve(&store, &committed, &participant).await,
        Err(ParticipantError::IntegrityIncident)
    );
    assert_eq!(
        store.decision(&op.id).await.unwrap().unwrap().outcome,
        Outcome::Commit
    );
    assert_eq!(
        store.participants(&op.id, 1).await.unwrap()[0].state(),
        ParticipantState::Prepared
    );
    assert_eq!(amount(&pa, &id).await, 0);
    println!("Retained contradictory-outcome evidence in {database}");
    pa.close().await;
    control_admin.close().await;
    administrator.close().await;
    store.close().await;
}
