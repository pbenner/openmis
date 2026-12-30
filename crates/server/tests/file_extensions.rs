//! Control publication contracts only. This harness has no file mutation or
//! native authorization adapter and makes no native AFS compatibility claim.
#[path = "file_extensions/deletion.rs"]
mod deletion;
#[path = "model_activation/fixture.rs"]
#[allow(
    dead_code,
    reason = "Shared isolated fixture includes native model helpers."
)]
mod fixture;
#[path = "file_extensions/receipts.rs"]
mod receipts;
use openmis_coordination::{
    control::ControlStore,
    coordinator::{
        CommitResult, CoordinatorError, Execution, Mutation, MutationPlan, ResultVerifier,
        Validation, Verification, WriteSet,
    },
    file_extensions::{
        AnnotationContent, AnnotationUpdate, ExtensionEffect, ExtensionIntent, OwnerRef,
        SnapshotFile, SnapshotManifest,
    },
    management::ManagementError,
    operation::{OperationRequest, OperationState, RequestIdentity},
};
use serde_json::json;
use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

#[test]
fn annotation_validation_rejects_jsonb_nul_without_rejecting_literal_escape_text() {
    for metadata in [json!({"nested":["\0"]}), json!({"nested":{"\0":"value"}})] {
        assert_eq!(
            AnnotationContent {
                description: String::new(),
                metadata
            }
            .validate(),
            Err(ManagementError::Invalid)
        );
    }
    AnnotationContent {
        description: "Notes".into(),
        metadata: json!({"literal":r"\u0000"}),
    }
    .validate()
    .unwrap();
}

struct Work {
    store: ControlStore,
    intent: ExtensionIntent,
    abort: bool,
    omit: bool,
}
impl Mutation for Work {
    fn databases(&self) -> Vec<String> {
        vec![]
    }
    async fn validate(&mut self, _: &mut Validation) -> Result<MutationPlan, CoordinatorError> {
        Ok(MutationPlan {
            allocated_ids: if matches!(self.intent.effect, ExtensionEffect::Snapshot(_)) {
                vec![self.intent.effect.id().into()]
            } else {
                Vec::new()
            },
            targets: vec![self.intent.effect.target()],
            publication_scopes: vec![self.intent.effect.owner().scope()],
            storage: BTreeMap::new(),
            storage_trees: BTreeMap::new(),
        })
    }
    async fn apply(&mut self, w: &mut WriteSet) -> Result<CommitResult, CoordinatorError> {
        if !self.omit {
            self.store
                .stage_file_extension(w.operation_id(), w.epoch(), &self.intent)
                .await
                .map_err(|e| match e {
                    ManagementError::Precondition => CoordinatorError::Precondition,
                    _ => CoordinatorError::Invalid,
                })?;
            self.store
                .stage_file_extension(w.operation_id(), w.epoch(), &self.intent)
                .await
                .map_err(|_| CoordinatorError::Invalid)?;
        }
        Ok(CommitResult {
            body: self.intent.result_body.clone(),
            identity: self.intent.result_identity.clone(),
        })
    }
    async fn before_prepare(&mut self, _: &mut WriteSet) -> Result<(), CoordinatorError> {
        if self.abort {
            Err(CoordinatorError::Business("fixture_abort".into()))
        } else {
            Ok(())
        }
    }
}
struct Verified;
impl ResultVerifier for Verified {
    async fn verify(&self, _: &Verification<'_>) -> Result<(), CoordinatorError> {
        Ok(())
    }
}
fn owner() -> OwnerRef {
    OwnerRef {
        kind: "objects".into(),
        id: "owner ü".into(),
    }
}
fn annotation(description: &str, previous_revision: Option<String>) -> ExtensionIntent {
    ExtensionIntent {
        effect: ExtensionEffect::Annotation(AnnotationUpdate {
            owner: owner(),
            file_id: "file-fixture".into(),
            previous_revision,
            content: AnnotationContent {
                description: description.into(),
                metadata: json!({"unit":"µm"}),
            },
        }),
        result_body: json!({"kind":"entity_file","value":{"id":"file-fixture","owner":owner()}})
            .to_string(),
        result_identity: json!({"kind":"entity_file","id":"file-fixture"}),
    }
}
fn request(intent: &ExtensionIntent, key: &str) -> OperationRequest {
    let (operation_id, payload) = match &intent.effect {
        ExtensionEffect::Annotation(a) => (
            "update_entity_file",
            json!({"description":a.content.description,"metadata":a.content.metadata.to_string()}),
        ),
        ExtensionEffect::Snapshot(s) => ("create_snapshot", json!({"label":s.label})),
        ExtensionEffect::DeleteSnapshot(_) => ("delete_snapshot", json!({})),
    };
    OperationRequest {
        principal: "extension-fixture".into(),
        idempotency_key: format!("file-extension-{key}-request"),
        identity: RequestIdentity {
            operation_id: operation_id.into(),
            target: intent.effect.target(),
            payload,
            preconditions: if let ExtensionEffect::DeleteSnapshot(s) = &intent.effect {
                BTreeMap::from([(intent.effect.target(), s.expected_revision.clone())])
            } else {
                BTreeMap::new()
            },
        },
    }
}

#[tokio::test]
async fn annotations_publish_atomically_keep_revision_history_and_reject_stale_updates() {
    let f = fixture::fixture().await;
    let c = f.coordinator(None).await;
    let first = annotation("Original description", None);
    let input = request(&first, "first");
    let Execution::Resolved(proof) = c
        .execute(
            input.clone(),
            Work {
                store: f.store.clone(),
                intent: first.clone(),
                abort: false,
                omit: false,
            },
            &Verified,
        )
        .await
        .unwrap()
    else {
        panic!("expected resolved")
    };
    assert!(
        f.store
            .file_annotation(&owner(), "file-fixture")
            .await
            .unwrap()
            .is_none()
    );
    let op = f.publication.publish(proof).await.unwrap();
    assert_eq!(op.state, OperationState::Completed);
    let saved = f
        .store
        .file_annotation(&owner(), "file-fixture")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(saved.content.description, "Original description");
    assert_eq!(saved.actor_id, "extension-fixture");
    assert!(!saved.at.is_empty());
    assert!(matches!(
        c.execute(
            input,
            Work {
                store: f.store.clone(),
                intent: first,
                abort: false,
                omit: false
            },
            &Verified
        )
        .await
        .unwrap(),
        Execution::Replay(_)
    ));
    for (key, previous, abort, omit) in [
        ("stale", None, false, false),
        ("abort", Some(saved.revision.clone()), true, false),
        ("missing-intent", Some(saved.revision.clone()), false, true),
    ] {
        let intent = annotation("must not publish", previous);
        let Execution::Resolved(proof) = c
            .execute(
                request(&intent, key),
                Work {
                    store: f.store.clone(),
                    intent,
                    abort,
                    omit,
                },
                &Verified,
            )
            .await
            .unwrap()
        else {
            panic!("must resolve failed operation")
        };
        assert_eq!(
            f.publication.publish(proof).await.unwrap().state,
            OperationState::Failed
        );
        assert_eq!(
            f.store
                .file_annotation(&owner(), "file-fixture")
                .await
                .unwrap()
                .unwrap(),
            saved
        );
    }
    let second = annotation("Updated description", Some(saved.revision));
    let Execution::Resolved(proof) = c
        .execute(
            request(&second, "second"),
            Work {
                store: f.store.clone(),
                intent: second,
                abort: false,
                omit: false,
            },
            &Verified,
        )
        .await
        .unwrap()
    else {
        panic!("expected resolved")
    };
    f.publication.publish(proof).await.unwrap();
    assert_eq!(
        f.store
            .file_annotation(&owner(), "file-fixture")
            .await
            .unwrap()
            .unwrap()
            .content
            .description,
        "Updated description"
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM openmis_control.file_annotation_event")
            .fetch_one(&f.admin)
            .await
            .unwrap(),
        2
    );
    assert!(
        sqlx::query("UPDATE openmis_control.file_annotation_event SET actor_id='invented'")
            .execute(&f.admin)
            .await
            .is_err()
    );
    let updated = f
        .store
        .file_annotation(&owner(), "file-fixture")
        .await
        .unwrap()
        .unwrap();
    let mut omitted = annotation("Description only", Some(updated.revision.clone()));
    if let ExtensionEffect::Annotation(a) = &mut omitted.effect {
        a.content.metadata = json!({"silently_changed":true});
    }
    let mut input = request(&omitted, "omitted-metadata");
    input
        .identity
        .payload
        .as_object_mut()
        .unwrap()
        .remove("metadata");
    let Execution::Resolved(proof) = c
        .execute(
            input,
            Work {
                store: f.store.clone(),
                intent: omitted,
                abort: false,
                omit: false,
            },
            &Verified,
        )
        .await
        .unwrap()
    else {
        panic!("expected resolved")
    };
    assert_eq!(
        f.publication.publish(proof).await.unwrap().state,
        OperationState::Failed
    );
    assert_eq!(
        f.store
            .file_annotation(&owner(), "file-fixture")
            .await
            .unwrap()
            .unwrap(),
        updated
    );
    f.close().await;
}

#[tokio::test]
async fn snapshot_manifests_are_immutable_bounded_and_do_not_leak_storage_into_receipts() {
    let f = fixture::fixture().await;
    let c = f.coordinator(None).await;
    let manifest = SnapshotManifest {
        id: "snapshot-fixture".into(),
        owner: owner(),
        label: "Before analysis ü".into(),
        entries: vec![SnapshotFile {
            logical_path: "/data ü".into(),
            file_id: "file-fixture".into(),
            version: "native-version".into(),
            size_bytes: 4,
            storage_reference: "private:native-location".into(),
        }],
    };
    let intent = ExtensionIntent { result_body:json!({"kind":"snapshot","value":{"id":manifest.id,"owner":manifest.owner,"label":manifest.label,"file_count":"1"}}).to_string(), result_identity:json!({"kind":"snapshot","id":manifest.id}), effect:ExtensionEffect::Snapshot(manifest.clone()) };
    let Execution::Resolved(proof) = c
        .execute(
            request(&intent, "snapshot"),
            Work {
                store: f.store.clone(),
                intent: intent.clone(),
                abort: false,
                omit: false,
            },
            &Verified,
        )
        .await
        .unwrap()
    else {
        panic!("expected resolved")
    };
    assert!(
        f.store
            .file_snapshot("snapshot-fixture")
            .await
            .unwrap()
            .is_none()
    );
    let receipt = f.publication.publish(proof).await.unwrap();
    assert_eq!(receipt.state, OperationState::Completed);
    assert!(
        !receipt
            .result_body
            .unwrap()
            .contains("private:native-location")
    );
    let saved = f
        .store
        .file_snapshot("snapshot-fixture")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(saved.manifest, manifest);
    assert_eq!(saved.actor_id, "extension-fixture");
    let Execution::Resolved(proof) = c
        .execute(
            request(&intent, "duplicate"),
            Work {
                store: f.store.clone(),
                intent,
                abort: false,
                omit: false,
            },
            &Verified,
        )
        .await
        .unwrap()
    else {
        panic!("expected resolved")
    };
    assert_eq!(
        f.publication.publish(proof).await.unwrap().state,
        OperationState::Failed
    );
    assert_eq!(
        f.store
            .file_snapshot("snapshot-fixture")
            .await
            .unwrap()
            .unwrap(),
        saved
    );
    assert!(
        sqlx::query("DELETE FROM openmis_control.file_snapshot")
            .execute(&f.admin)
            .await
            .is_err()
    );
    let mut invalid = manifest;
    invalid.entries.push(invalid.entries[0].clone());
    assert_eq!(invalid.validate(), Err(ManagementError::Invalid));
    invalid.entries.pop();
    invalid.entries[0].storage_reference = "x".repeat(8 * 1024 * 1024);
    assert_eq!(invalid.validate(), Err(ManagementError::Capacity));
    f.close().await;
}

struct InterruptDecision(AtomicBool);
impl openmis_coordination::coordinator::CoordinatorObserver for InterruptDecision {
    fn reached(
        &self,
        event: &openmis_coordination::coordinator::CoordinatorEvent<'_>,
    ) -> Result<(), CoordinatorError> {
        if event.point == openmis_coordination::coordinator::CoordinatorPoint::DecisionCommitted
            && !self.0.swap(true, Ordering::SeqCst)
        {
            Err(CoordinatorError::Interrupted)
        } else {
            Ok(())
        }
    }
}
#[tokio::test]
async fn extension_recovery_publishes_sealed_intent_without_reexecuting_the_request() {
    let f = fixture::fixture().await;
    let c = f
        .coordinator(Some(Arc::new(InterruptDecision(AtomicBool::new(false)))))
        .await;
    let intent = annotation("Survives restart", None);
    let Execution::Pending { operation_id, .. } = c
        .execute(
            request(&intent, "recovery"),
            Work {
                store: f.store.clone(),
                intent: intent.clone(),
                abort: false,
                omit: false,
            },
            &Verified,
        )
        .await
        .unwrap()
    else {
        panic!("must interrupt after decision")
    };
    assert!(
        f.store
            .file_annotation(&owner(), "file-fixture")
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(
        f.store
            .stage_file_extension(&operation_id, 1, &intent)
            .await,
        Err(ManagementError::Precondition)
    );
    assert!(
        sqlx::query("UPDATE openmis_control.file_extension_intent SET document='{}'")
            .execute(&f.admin)
            .await
            .is_err()
    );
    drop(c);
    let c = f.coordinator(None).await;
    let Execution::Resolved(proof) = c.resume_decided(&operation_id, &Verified).await.unwrap()
    else {
        panic!("must resume sealed decision")
    };
    let receipt = f.publication.publish(proof).await.unwrap();
    assert_eq!(receipt.state, OperationState::Completed);
    let saved = f
        .store
        .file_annotation(&owner(), "file-fixture")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(saved.content.description, "Survives restart");
    let decision_at:String=sqlx::query_scalar("SELECT to_char(decided_at AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') FROM openmis_control.decision WHERE operation_id=$1").bind(&operation_id).fetch_one(&f.admin).await.unwrap();
    assert_eq!(saved.at, decision_at);
    f.close().await;
}
