#[path = "support/isolated.rs"]
mod isolated;
use openmis_coordination::{
    inspection::{OperationQuery, OperationScope},
    operation::{
        AdmissionEvidence, OperationLimits, OperationRequest, OperationState, RequestIdentity,
    },
};
use serde_json::json;
use std::collections::BTreeMap;

#[tokio::test]
async fn cursors_bind_principal_filter_limit_and_admin_scope_and_expire() {
    let db = isolated::create().await;
    assert!(!db.installation.is_empty());
    let scope = OperationScope {
        principal: "reader".into(),
        administrator: false,
    };
    let query = OperationQuery {
        scope: scope.clone(),
        state: None,
        limit: 2,
    };
    let mut ids = Vec::new();
    for i in 0..3 {
        let admission = db
            .store
            .admit_operation(
                OperationRequest {
                    principal: scope.principal.clone(),
                    idempotency_key: format!("operation-page-key-{i}"),
                    identity: RequestIdentity {
                        operation_id: "update_entity".into(),
                        target: format!("record-{i}"),
                        payload: json!({}),
                        preconditions: BTreeMap::new(),
                    },
                },
                1,
                OperationLimits {
                    max_pending: 10,
                    max_request_bytes: 4096,
                    max_targets: 4,
                },
                || async {
                    Ok(AdmissionEvidence {
                        participants: vec![],
                        allocated_ids: vec![],
                        targets: vec![format!("record-{i}")],
                    })
                },
            )
            .await
            .unwrap();
        ids.push(admission.operation.id);
    }
    assert_eq!(
        db.store
            .operation_candidates(&query, None, 2)
            .await
            .unwrap(),
        ids[..2]
    );
    let cursor = db.store.operation_cursor(&query, &ids[1]).await.unwrap();
    assert_eq!(
        db.store
            .resolve_operation_cursor(&query, &cursor)
            .await
            .unwrap(),
        ids[1]
    );
    assert_eq!(
        db.store
            .operation_candidates(&query, Some(&ids[1]), 2)
            .await
            .unwrap(),
        ids[2..]
    );
    for changed in [
        OperationQuery {
            limit: 1,
            ..query.clone()
        },
        OperationQuery {
            state: Some(OperationState::Accepted),
            ..query.clone()
        },
        OperationQuery {
            scope: OperationScope {
                principal: "other".into(),
                administrator: false,
            },
            ..query.clone()
        },
        OperationQuery {
            scope: OperationScope {
                administrator: true,
                ..scope.clone()
            },
            ..query.clone()
        },
    ] {
        assert!(
            db.store
                .resolve_operation_cursor(&changed, &cursor)
                .await
                .is_err()
        );
    }
    let other = OperationScope {
        principal: "other".into(),
        administrator: false,
    };
    assert!(
        db.store
            .inspect_operation(&other, &ids[0], 8192)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        db.store
            .inspect_operation(
                &OperationScope {
                    administrator: true,
                    ..other
                },
                &ids[0],
                8192
            )
            .await
            .unwrap()
            .is_some()
    );
    assert!(
        db.store
            .inspect_operation(&scope, &ids[0], 1)
            .await
            .is_err()
    );
    sqlx::query("UPDATE openmis_control.operation_cursor SET expires_at=clock_timestamp()-interval '1 second'").execute(&db.admin).await.unwrap();
    assert!(
        db.store
            .resolve_operation_cursor(&query, &cursor)
            .await
            .is_err()
    );
    db.admin.close().await;
    db.store.close().await;
}
