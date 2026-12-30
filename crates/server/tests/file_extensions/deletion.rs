use super::*;
use openmis_contracts::{Wire, dto};
use openmis_coordination::coordinator::{CoordinatorEvent, CoordinatorObserver, CoordinatorPoint};

struct Interrupt(AtomicBool);
impl CoordinatorObserver for Interrupt {
    fn reached(&self, e: &CoordinatorEvent<'_>) -> Result<(), CoordinatorError> {
        if e.point == CoordinatorPoint::DecisionCommitted && !self.0.swap(true, Ordering::SeqCst) {
            return Err(CoordinatorError::Interrupted);
        }
        Ok(())
    }
}
#[tokio::test]
async fn snapshot_retirement_is_revision_bound_atomic_recoverable_and_keeps_audit_history() {
    let f = fixture::fixture().await;
    let c = f.coordinator(None).await;
    let manifest = SnapshotManifest {
        id: "snapshot-retirement-fixture".into(),
        owner: owner(),
        label: "Retained native history".into(),
        entries: Vec::new(),
    };
    let intent = ExtensionIntent {
        result_body: json!({"kind":"snapshot","value":{"id":manifest.id,"owner":manifest.owner,"label":manifest.label,"file_count":"0"}}).to_string(),
        result_identity: json!({"kind":"snapshot","id":manifest.id}), effect: ExtensionEffect::Snapshot(manifest.clone()),
    };
    let work = |intent, abort, omit| Work {
        store: f.store.clone(),
        intent,
        abort,
        omit,
    };
    let Execution::Resolved(proof) = c
        .execute(
            request(&intent, "retirement-create"),
            work(intent, false, false),
            &Verified,
        )
        .await
        .unwrap()
    else {
        panic!("create resolves")
    };
    f.publication.publish(proof).await.unwrap();
    let saved = f.store.file_snapshot(&manifest.id).await.unwrap().unwrap();
    for (case, abort, omit) in [
        ("stale", false, false),
        ("owner", false, false),
        ("abort", true, false),
        ("missing-intent", false, true),
        ("missing-precondition", false, false),
        ("wrong-result", false, false),
    ] {
        let mut intent = ExtensionIntent::delete_snapshot(&saved).unwrap();
        let ExtensionEffect::DeleteSnapshot(delete) = &mut intent.effect else {
            unreachable!()
        };
        if case == "stale" {
            delete.expected_revision = "stale-control-revision".into();
        }
        if case == "owner" {
            delete.owner.id = "another-owner".into();
        }
        if case == "wrong-result" {
            intent.result_body = json!({"kind":"deletion","value":{"target_type":"snapshot","target_id":manifest.id,"purged":true}}).to_string();
        }
        let mut input = request(&intent, case);
        if case == "missing-precondition" {
            input.identity.preconditions.clear();
        }
        let Execution::Resolved(proof) = c
            .execute(input, work(intent, abort, omit), &Verified)
            .await
            .unwrap()
        else {
            panic!("invalid deletion resolves")
        };
        let op = f.publication.publish(proof).await.unwrap();
        assert_eq!(op.state, OperationState::Failed, "{case}");
        assert_eq!(
            f.store.file_snapshot(&manifest.id).await.unwrap(),
            Some(saved.clone())
        );
    }
    let interrupted = f
        .coordinator(Some(Arc::new(Interrupt(AtomicBool::new(false)))))
        .await;
    let intent = ExtensionIntent::delete_snapshot(&saved).unwrap();
    let input = request(&intent, "retirement-commit");
    let Execution::Pending { operation_id, .. } = interrupted
        .execute(input.clone(), work(intent.clone(), false, false), &Verified)
        .await
        .unwrap()
    else {
        panic!("interrupt after decision")
    };
    assert_eq!(
        f.store.file_snapshot(&manifest.id).await.unwrap(),
        Some(saved.clone())
    );
    let Execution::Resolved(proof) = c.resume_decided(&operation_id, &Verified).await.unwrap()
    else {
        panic!("recover deletion")
    };
    assert_eq!(
        f.store.file_snapshot(&manifest.id).await.unwrap(),
        Some(saved.clone())
    );
    let op = f.publication.publish(proof).await.unwrap();
    assert_eq!(op.state, OperationState::Completed);
    assert!(matches!(
        dto::OperationResult::from_json(op.result_body.as_ref().unwrap()).unwrap(),
        dto::OperationResult::Deletion { .. }
    ));
    assert!(f.store.file_snapshot(&manifest.id).await.unwrap().is_none());
    let retained: serde_json::Value =
        sqlx::query_scalar("SELECT manifest FROM openmis_control.file_snapshot WHERE id=$1")
            .bind(&manifest.id)
            .fetch_one(&f.admin)
            .await
            .unwrap();
    assert_eq!(retained, serde_json::to_value(&manifest).unwrap());
    let (revision, actor, exact_time): (String,String,bool) = sqlx::query_as("SELECT r.snapshot_revision,r.actor_id,r.deleted_at=d.decided_at FROM openmis_control.file_snapshot_deletion r JOIN openmis_control.decision d ON d.operation_id=r.operation_id WHERE r.snapshot_id=$1").bind(&manifest.id).fetch_one(&f.admin).await.unwrap();
    assert_eq!(revision, saved.revision);
    assert_eq!(actor, input.principal);
    assert!(exact_time);
    assert!(sqlx::query("UPDATE openmis_control.file_snapshot_deletion SET actor_id='changed' WHERE snapshot_id=$1").bind(&manifest.id).execute(&f.admin).await.is_err());
    assert!(
        sqlx::query("DELETE FROM openmis_control.file_snapshot_deletion WHERE snapshot_id=$1")
            .bind(&manifest.id)
            .execute(&f.admin)
            .await
            .is_err()
    );
    let rights: (bool, bool) = sqlx::query_as("SELECT has_table_privilege('fixture_runtime','openmis_control.file_snapshot_deletion','UPDATE'),has_table_privilege('fixture_runtime','openmis_control.file_snapshot_deletion','DELETE')").fetch_one(&f.admin).await.unwrap();
    assert_eq!(rights, (false, false));
    let Execution::Replay(replay) = c
        .execute(input, work(intent.clone(), false, false), &Verified)
        .await
        .unwrap()
    else {
        panic!("idempotent delete")
    };
    assert_eq!(replay.result_body, op.result_body);
    let Execution::Resolved(proof) = c
        .execute(
            request(&intent, "already-retired"),
            work(intent, false, false),
            &Verified,
        )
        .await
        .unwrap()
    else {
        panic!("retired group rejected")
    };
    assert_eq!(
        f.publication.publish(proof).await.unwrap().state,
        OperationState::Failed
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM openmis_control.file_snapshot_deletion WHERE snapshot_id=$1"
        )
        .bind(&manifest.id)
        .fetch_one(&f.admin)
        .await
        .unwrap(),
        1
    );
    f.close().await;
}
