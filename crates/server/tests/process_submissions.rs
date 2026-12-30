//! Real PostgreSQL commit/publication/recovery tests using controlled participants.
//! No native data compatibility or physical writer-fencing claim is made here.
#[path = "process_submissions/support.rs"]
mod support;
#[path = "process_submissions/transfers.rs"]
mod transfers;
#[path = "process_submissions/work.rs"]
mod work;
use openmis_coordination::{
    coordinator::{Coordinator, CoordinatorLimits, Execution},
    operation::{OperationLimits, OperationState},
    participant::PgInventory,
    process_submission::{SubmissionContext, SubmissionIntent},
    publication::{Publication, ReadLimits},
    storage_participant::StorageInventory,
};
use serde_json::{Value, json};
use std::{
    sync::{Arc, atomic::AtomicBool},
    time::Duration,
};
use work::{Interrupt, Verifier, Work};
async fn coordinator(
    store: openmis_coordination::control::ControlStore,
    interrupt: bool,
) -> Coordinator {
    Coordinator::open(
        store.clone(),
        1,
        PgInventory::connect(vec![support::participant()])
            .await
            .unwrap(),
        StorageInventory::open(store, vec![], None).await.unwrap(),
        CoordinatorLimits {
            operations: OperationLimits {
                max_pending: 64,
                max_request_bytes: 65536,
                max_targets: 64,
            },
            max_active: 2,
            max_result_bytes: 65536,
        },
        interrupt.then(|| {
            Arc::new(Interrupt(AtomicBool::new(true)))
                as Arc<dyn openmis_coordination::coordinator::CoordinatorObserver>
        }),
    )
    .await
    .unwrap()
}
#[tokio::test]
async fn process_provenance_is_atomic_pinned_unique_and_recoverable_without_current_head_revalidation()
 {
    let (store, process) = support::setup().await;
    let verifier = Verifier(support::participant_pool().await);
    let publication = Publication::new(
        store.clone(),
        ReadLimits {
            max_resources: 64,
            max_response_bytes: 65536,
            max_active_reads: 2,
            max_wait: Duration::ZERO,
            poll_interval: Duration::from_millis(10),
            deadline: Duration::from_secs(10),
        },
    )
    .unwrap();
    let context:SubmissionContext=serde_json::from_value(json!({"process_id":process["id"],"process_revision":process["revision"],"node_id":"measure","binding_role":"output","binding":process["steps"][0]["outputs"][0]})).unwrap();
    let admin = support::admin().await;
    for (name, stage, mismatch, changed, interrupt, expected) in [
        (
            "success",
            true,
            false,
            false,
            false,
            OperationState::Completed,
        ),
        (
            "missing-intent",
            false,
            false,
            false,
            false,
            OperationState::Failed,
        ),
        (
            "mismatched-result",
            true,
            true,
            false,
            false,
            OperationState::Failed,
        ),
        (
            "head-changed-before-decision",
            true,
            false,
            true,
            false,
            OperationState::Failed,
        ),
        (
            "decided-recovery",
            true,
            false,
            false,
            true,
            OperationState::Completed,
        ),
    ] {
        let head = store
            .process_definition(&context.process_id, None)
            .await
            .unwrap();
        let intent = SubmissionIntent {
            context: context.clone(),
            observed_head_revision: head.revision,
            entity_kind: "objects".into(),
            entity_id: format!("fixture-{name}-{}", context.process_id),
            entity_revision: "fixture-revision:1".into(),
        };
        let request = support::request(
            "create_entity",
            "records:objects",
            json!({"type_code":"QUALITY_SPECIMEN","process_context":context}),
            None,
        );
        let input = || Work {
            store: store.clone(),
            intent: intent.clone(),
            stage,
            mismatched_result: mismatch,
            change_before_decision: changed,
        };
        let coordinator = coordinator(store.clone(), interrupt).await;
        let execution = coordinator
            .execute(request.clone(), input(), &verifier)
            .await
            .unwrap();
        let proof = match execution {
            Execution::Resolved(proof) => proof,
            Execution::Pending { operation_id, .. } if interrupt => {
                let count: i64 = sqlx::query_scalar(
                    "SELECT count(*) FROM openmis_control.process_submission WHERE operation_id=$1",
                )
                .bind(&operation_id)
                .fetch_one(&admin)
                .await
                .unwrap();
                assert_eq!(count, 0, "decided work is not yet a published submission");
                support::change_head(&store, &context.process_id).await;
                match coordinator
                    .resume_decided(&operation_id, &verifier)
                    .await
                    .unwrap()
                {
                    Execution::Resolved(proof) => proof,
                    other => panic!(
                        "recovery failed: {}",
                        matches!(other, Execution::Pending { .. })
                    ),
                }
            }
            _ => panic!("unexpected execution result for {name}"),
        };
        let operation = publication.publish(proof).await.unwrap();
        assert_eq!(operation.state, expected, "{name}");
        let rows:Vec<(String,String,String,String)>=sqlx::query_as("SELECT process_revision,node_id,entity_revision,actor_id FROM openmis_control.process_submission WHERE operation_id=$1").bind(&operation.id).fetch_all(&admin).await.unwrap();
        if expected == OperationState::Completed {
            assert_eq!(
                rows,
                [(
                    context.process_revision.clone(),
                    context.node_id.clone(),
                    intent.entity_revision.clone(),
                    request.principal.clone()
                )]
            );
        } else {
            assert!(
                rows.is_empty(),
                "failed operations have no successful provenance"
            );
        }
        assert!(matches!(
            coordinator
                .execute(request.clone(), input(), &verifier)
                .await
                .unwrap(),
            Execution::Replay(_)
        ));
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM openmis_control.process_submission WHERE operation_id=$1",
        )
        .bind(&operation.id)
        .fetch_one(&admin)
        .await
        .unwrap();
        assert_eq!(count, rows.len() as i64);
        let mut changed_request = request;
        changed_request.identity.payload["process_context"]["node_id"] = json!("other");
        assert!(
            store
                .lookup_operation_request(&changed_request)
                .await
                .is_err(),
            "context belongs to idempotency identity"
        );
    }
    let before: Vec<Value> = sqlx::query_scalar(
        "SELECT to_jsonb(p) FROM openmis_control.process_submission p ORDER BY operation_id",
    )
    .fetch_all(&admin)
    .await
    .unwrap();
    support::change_head(&store, &context.process_id).await;
    let after: Vec<Value> = sqlx::query_scalar(
        "SELECT to_jsonb(p) FROM openmis_control.process_submission p ORDER BY operation_id",
    )
    .fetch_all(&admin)
    .await
    .unwrap();
    assert_eq!(
        before, after,
        "workflow edits cannot reinterpret historical submissions"
    );
    assert!(
        sqlx::query("UPDATE openmis_control.process_submission SET node_id='rewritten'")
            .execute(&admin)
            .await
            .is_err()
    );
    assert!(
        sqlx::query("DELETE FROM openmis_control.process_submission")
            .execute(&admin)
            .await
            .is_err()
    );
    transfers::cases(&store, &publication).await;
    admin.close().await;
    store.close().await;
}
