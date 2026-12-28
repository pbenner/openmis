//! Durable request identity against a separate, explicitly enabled control fixture.
//! This fixture performs no native mutations and does not establish writer fencing.
mod support;
use openmis_coordination::{
    control::ControlStore,
    operation::{OperationError, OperationLimits, OperationState},
};
use serde_json::json;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use support::*;

#[tokio::test]
async fn replicas_reserve_one_identity_and_replay_before_preconditions() {
    let store = setup().await;
    let peer = ControlStore::connect(configuration("CONTROL_RUNTIME_TEST"))
        .await
        .unwrap();
    let input = request();
    let checks = Arc::new(AtomicUsize::new(0));
    let callback = || {
        let checks = Arc::clone(&checks);
        async move {
            checks.fetch_add(1, Ordering::SeqCst);
            Ok(evidence())
        }
    };
    let (a, b) = tokio::join!(
        store.admit_operation(input.clone(), 1, limits(), callback),
        peer.admit_operation(input.clone(), 1, limits(), callback)
    );
    let a = a.unwrap();
    let b = b.unwrap();
    assert_eq!(a.operation.id, b.operation.id);
    assert_ne!(a.replayed, b.replayed);
    assert_eq!(checks.load(Ordering::SeqCst), 1);
    assert_eq!(a.operation.allocated_ids, evidence().allocated_ids);
    let replay = peer
        .admit_operation(input.clone(), 1, limits(), || async {
            Err(OperationError::PreconditionFailed)
        })
        .await
        .unwrap();
    assert!(replay.replayed);
    assert_eq!(replay.operation.id, a.operation.id);
    let mut different = input.clone();
    different.identity.payload = json!({"properties":{}});
    assert_eq!(
        peer.admit_operation(different, 1, limits(), || async { Ok(evidence()) })
            .await
            .unwrap_err(),
        OperationError::Conflict
    );
    assert!(
        peer.operation_for("unrelated-principal", &a.operation.id)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        peer.operation_for(&input.principal, &a.operation.id)
            .await
            .unwrap()
            .is_some()
    );
    assert!(!format!("{:?}", a.operation).contains("revision-before"));
    store.close().await;
    peer.close().await;
}
#[tokio::test]
async fn rejected_preconditions_stale_owner_and_unsafe_transitions_have_no_accepted_effect() {
    let store = setup().await;
    let input = request();
    assert_eq!(
        store
            .admit_operation(input.clone(), 1, limits(), || async {
                Err(OperationError::PreconditionFailed)
            })
            .await
            .unwrap_err(),
        OperationError::PreconditionFailed
    );
    assert!(
        store
            .lookup_operation_request(&input)
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(
        store
            .admit_operation(input.clone(), 2, limits(), || async { Ok(evidence()) })
            .await
            .unwrap_err(),
        OperationError::StaleOwner
    );
    let admitted = store
        .admit_operation(input, 1, limits(), || async { Ok(evidence()) })
        .await
        .unwrap();
    assert_eq!(
        store
            .transition_operation(
                &admitted.operation.id,
                admitted.operation.revision,
                1,
                OperationState::Completed,
                None,
                None
            )
            .await
            .unwrap_err(),
        OperationError::IllegalTransition
    );
    let preparing = store
        .transition_operation(
            &admitted.operation.id,
            admitted.operation.revision,
            1,
            OperationState::Preparing,
            None,
            None,
        )
        .await
        .unwrap();
    assert_eq!(preparing.state, OperationState::Preparing);
    assert_eq!(
        store
            .transition_operation(
                &preparing.id,
                admitted.operation.revision,
                1,
                OperationState::Prepared,
                None,
                None
            )
            .await
            .unwrap_err(),
        OperationError::Conflict
    );
    let prepared = store
        .transition_operation(
            &preparing.id,
            preparing.revision,
            1,
            OperationState::Prepared,
            None,
            None,
        )
        .await
        .unwrap();
    assert_eq!(
        store
            .transition_operation(
                &prepared.id,
                prepared.revision,
                1,
                OperationState::CommitDecided,
                None,
                None
            )
            .await
            .unwrap_err(),
        OperationError::DecisionRequired
    );
    store.close().await;
}
#[tokio::test]
async fn seven_day_response_pruning_keeps_permanent_replay_identity_and_allocations() {
    let store = setup().await;
    let input = request();
    let admitted = store
        .admit_operation(input.clone(), 1, limits(), || async { Ok(evidence()) })
        .await
        .unwrap();
    // T024 owns durable decision creation. Seed a finished old receipt explicitly
    // as fixture owner to test pruning without claiming native mutation acceptance.
    let admin = admin().await;
    sqlx::query("UPDATE openmis_control.operation SET state='completed',decision='commit',result_body=$2,result_identity=$3,completed_at=clock_timestamp()-interval '8 days' WHERE id=$1")
        .bind(&admitted.operation.id).bind("{\"kind\":\"entity\",\"value\":{\"id\":\"native-result-allocated-once\"}}")
        .bind(json!({"kind":"entity","id":"native-result-allocated-once"})).execute(&admin).await.unwrap();
    assert!(store.prune_operation_results(100).await.unwrap() >= 1);
    let replay = store
        .admit_operation(input.clone(), 1, limits(), || async {
            panic!("Pruning must not execute business admission again")
        })
        .await
        .unwrap();
    assert!(replay.replayed);
    assert_eq!(replay.operation.id, admitted.operation.id);
    assert!(replay.operation.result_pruned);
    assert!(replay.operation.result_body.is_none());
    assert!(replay.operation.request_body.is_none());
    assert_eq!(replay.operation.allocated_ids, evidence().allocated_ids);
    assert_eq!(
        replay.operation.result_identity.unwrap()["id"],
        "native-result-allocated-once"
    );
    let mut conflict = input;
    conflict
        .identity
        .preconditions
        .insert("entity-1".into(), "different-revision".into());
    assert_eq!(
        store.lookup_operation_request(&conflict).await.unwrap_err(),
        OperationError::Conflict
    );
    assert!(
        sqlx::query("DELETE FROM openmis_control.operation WHERE id=$1")
            .bind(&admitted.operation.id)
            .execute(&admin)
            .await
            .is_err(),
        "Ordinary cleanup cannot delete a tombstone"
    );
    admin.close().await;
    store.close().await;
}

#[tokio::test]
async fn pending_capacity_is_shared_between_replicas_and_does_not_block_replays() {
    let store = setup().await;
    let peer = ControlStore::connect(configuration("CONTROL_RUNTIME_TEST"))
        .await
        .unwrap();
    let admin = admin().await;
    let pending:i64=sqlx::query_scalar("SELECT count(*) FROM openmis_control.operation WHERE state NOT IN ('completed','failed','cancelled')").fetch_one(&admin).await.unwrap();
    let budget = OperationLimits {
        max_pending: u32::try_from(pending + 1).unwrap(),
        ..limits()
    };
    let first = request();
    let second = request();
    let (a, b) = tokio::join!(
        store.admit_operation(first.clone(), 1, budget, || async { Ok(evidence()) }),
        peer.admit_operation(second.clone(), 1, budget, || async { Ok(evidence()) })
    );
    let winner = match (a, b) {
        (Ok(_), Err(OperationError::Capacity)) => first,
        (Err(OperationError::Capacity), Ok(_)) => second,
        _ => panic!("Exactly one available pending slot must be reserved"),
    };
    let replay = peer
        .admit_operation(winner, 1, budget, || async {
            panic!("Replay must not validate fresh intent")
        })
        .await
        .unwrap();
    assert!(replay.replayed);
    admin.close().await;
    peer.close().await;
    store.close().await;
}

#[tokio::test]
async fn keys_are_principal_scoped_and_recent_receipts_are_retained() {
    let store = setup().await;
    let input = request();
    let first = store
        .admit_operation(input.clone(), 1, limits(), || async { Ok(evidence()) })
        .await
        .unwrap();
    let mut other = input.clone();
    other.principal.push_str("-other");
    let second = store
        .admit_operation(other, 1, limits(), || async { Ok(evidence()) })
        .await
        .unwrap();
    assert_ne!(first.operation.id, second.operation.id);
    let admin = admin().await;
    sqlx::query("UPDATE openmis_control.operation SET state='completed',decision='commit',result_body='{}',result_identity=$2,completed_at=clock_timestamp() WHERE id=$1").bind(&first.operation.id).bind(json!({"kind":"entity","id":"result"})).execute(&admin).await.unwrap();
    store.prune_operation_results(100).await.unwrap();
    let recent = store
        .lookup_operation_request(&input)
        .await
        .unwrap()
        .unwrap();
    assert!(!recent.result_pruned);
    assert!(recent.result_body.is_some());
    assert!(
        sqlx::query(
            "UPDATE openmis_control.operation SET idempotency_key='changed-key-000000' WHERE id=$1"
        )
        .bind(&first.operation.id)
        .execute(&admin)
        .await
        .is_err()
    );
    assert!(
        sqlx::query("UPDATE openmis_control.operation SET decision='abort' WHERE id=$1")
            .bind(&first.operation.id)
            .execute(&admin)
            .await
            .is_err()
    );
    admin.close().await;
    store.close().await;
}
