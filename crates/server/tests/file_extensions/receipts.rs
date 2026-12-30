use super::*;

#[tokio::test]
async fn annotation_receipts_reject_forged_attribution_and_different_content() {
    let f = fixture::fixture().await;
    let c = f.coordinator(None).await;
    for (index, field, value) in [
        (0, "actor_id", json!("other-actor")),
        (1, "at", json!("2000-01-01T00:00:00.000000Z")),
        (2, "description", json!("different content")),
        (3, "metadata", json!("{}")),
    ] {
        let mut intent = annotation("Expected content", None);
        let ExtensionEffect::Annotation(update) = &intent.effect else {
            unreachable!()
        };
        let mut body: serde_json::Value = serde_json::from_str(&intent.result_body).unwrap();
        body["value"]["description"] = json!(update.content.description);
        body["value"]["metadata"] = json!(update.content.metadata.to_string());
        body["value"]["annotation_modified"] = json!({"actor_id":"extension-fixture","at":null});
        if matches!(field, "at" | "actor_id") {
            body["value"]["annotation_modified"][field] = value;
        } else {
            body["value"][field] = value;
        }
        intent.result_body = body.to_string();
        let Execution::Resolved(proof) = c
            .execute(
                request(&intent, &format!("invalid-attribution-{index}")),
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
            panic!("reject before commit")
        };
        let receipt = f.publication.publish(proof).await.unwrap();
        assert_eq!(receipt.state, OperationState::Failed);
        assert!(
            f.store
                .file_annotation(&owner(), "file-fixture")
                .await
                .unwrap()
                .is_none()
        );
    }
    f.close().await;
}

#[tokio::test]
async fn annotation_receipt_uses_the_published_attribution_after_recovery() {
    let f = fixture::fixture().await;
    let c = f
        .coordinator(Some(Arc::new(InterruptDecision(AtomicBool::new(false)))))
        .await;
    let mut intent = annotation("Native bytes unchanged", None);
    let mut body: serde_json::Value = serde_json::from_str(&intent.result_body).unwrap();
    let ExtensionEffect::Annotation(update) = &intent.effect else {
        unreachable!()
    };
    body["value"]["description"] = json!(update.content.description);
    body["value"]["metadata"] = json!(update.content.metadata.to_string());
    body["value"]["annotation_modified"] = json!({"actor_id":"extension-fixture","at":null});
    intent.result_body = body.to_string();
    let requested = request(&intent, "annotation-attribution");
    let work = || Work {
        store: f.store.clone(),
        intent: intent.clone(),
        abort: false,
        omit: false,
    };
    let Execution::Pending { operation_id, .. } = c
        .execute(requested.clone(), work(), &Verified)
        .await
        .unwrap()
    else {
        panic!("interrupt after decision")
    };
    let decision = || openmis_coordination::decision::DecisionInput {
        outcome: openmis_coordination::operation::Outcome::Commit,
        result_body: Some(intent.result_body.clone()),
        result_identity: Some(intent.result_identity.clone()),
        error_code: None,
        max_result_bytes: 65536,
    };
    f.store
        .record_decision(&operation_id, 1, decision())
        .await
        .unwrap();
    drop(c);
    let c = f.coordinator(None).await;
    let Execution::Resolved(proof) = c.resume_decided(&operation_id, &Verified).await.unwrap()
    else {
        panic!("recover")
    };
    let receipt = f.publication.publish(proof).await.unwrap();
    let saved = f
        .store
        .file_annotation(&update.owner, &update.file_id)
        .await
        .unwrap()
        .unwrap();
    let body: serde_json::Value =
        serde_json::from_str(receipt.result_body.as_ref().unwrap()).unwrap();
    assert_eq!(body["value"]["annotation_modified"]["at"], saved.at);
    assert_eq!(
        body["value"]["annotation_modified"]["actor_id"],
        saved.actor_id
    );
    let Execution::Replay(replay) = c.execute(requested, work(), &Verified).await.unwrap() else {
        panic!("replay")
    };
    assert_eq!(replay.result_body, receipt.result_body);
    f.close().await;
}

struct SnapshotWork {
    store: ControlStore,
    manifest: SnapshotManifest,
}
impl Mutation for SnapshotWork {
    fn databases(&self) -> Vec<String> {
        vec![]
    }
    async fn validate(&mut self, _: &mut Validation) -> Result<MutationPlan, CoordinatorError> {
        Ok(MutationPlan {
            allocated_ids: vec![self.manifest.id.clone()],
            targets: vec![self.manifest.owner.scope()],
            publication_scopes: vec![self.manifest.owner.scope()],
            storage: BTreeMap::new(),
            storage_trees: BTreeMap::new(),
        })
    }
    async fn apply(&mut self, w: &mut WriteSet) -> Result<CommitResult, CoordinatorError> {
        let intent =
            ExtensionIntent::snapshot(self.manifest.clone(), w.operation_id(), "extension-fixture")
                .unwrap();
        for (field, value) in [
            ("actor_id", "another-actor"),
            ("at", "2000-01-01T00:00:00.000000Z"),
        ] {
            let mut invalid = intent.clone();
            let mut body: serde_json::Value = serde_json::from_str(&invalid.result_body).unwrap();
            body["value"]["created"][field] = json!(value);
            invalid.result_body = body.to_string();
            assert_eq!(
                self.store
                    .stage_file_extension(w.operation_id(), w.epoch(), &invalid)
                    .await,
                Err(ManagementError::Invalid)
            );
        }
        self.store
            .stage_file_extension(w.operation_id(), w.epoch(), &intent)
            .await
            .map_err(|_| CoordinatorError::Invalid)?;
        Ok(CommitResult {
            body: intent.result_body,
            identity: intent.result_identity,
        })
    }
    async fn before_prepare(&mut self, _: &mut WriteSet) -> Result<(), CoordinatorError> {
        Ok(())
    }
}

struct BeforeDecision;
impl openmis_coordination::coordinator::CoordinatorObserver for BeforeDecision {
    fn reached(
        &self,
        event: &openmis_coordination::coordinator::CoordinatorEvent<'_>,
    ) -> Result<(), CoordinatorError> {
        if event.point == openmis_coordination::coordinator::CoordinatorPoint::BeforeDecision {
            Err(CoordinatorError::Interrupted)
        } else {
            Ok(())
        }
    }
}
#[tokio::test]
async fn completed_snapshot_receipt_over_budget_records_abort_without_publishing_a_manifest() {
    let f = fixture::fixture().await;
    let c = f.coordinator(Some(Arc::new(BeforeDecision))).await;
    let manifest = SnapshotManifest {
        id: "snapshot-budget".into(),
        owner: owner(),
        label: "Bounded receipt".into(),
        entries: vec![],
    };
    let draft =
        ExtensionIntent::snapshot(manifest.clone(), "pending-operation", "extension-fixture")
            .unwrap();
    let Execution::Pending { operation_id, .. } = c
        .execute(
            request(&draft, "snapshot-budget"),
            SnapshotWork {
                store: f.store.clone(),
                manifest: manifest.clone(),
            },
            &Verified,
        )
        .await
        .unwrap()
    else {
        panic!("must interrupt before decision")
    };
    let template =
        ExtensionIntent::snapshot(manifest.clone(), &operation_id, "extension-fixture").unwrap();
    f.store
        .record_decision(
            &operation_id,
            1,
            openmis_coordination::decision::DecisionInput {
                outcome: openmis_coordination::operation::Outcome::Commit,
                max_result_bytes: template.result_body.len() as u32,
                result_body: Some(template.result_body),
                result_identity: Some(template.result_identity),
                error_code: None,
            },
        )
        .await
        .unwrap();
    drop(c);
    let c = f.coordinator(None).await;
    let Execution::Resolved(proof) = c.resume_decided(&operation_id, &Verified).await.unwrap()
    else {
        panic!("must resolve abort")
    };
    let receipt = f.publication.publish(proof).await.unwrap();
    assert_eq!(receipt.state, OperationState::Failed);
    assert_eq!(
        receipt.error_code.as_deref(),
        Some("invalid_file_extension")
    );
    assert!(f.store.file_snapshot(&manifest.id).await.unwrap().is_none());
    f.close().await;
}
#[tokio::test]
async fn snapshot_receipt_attribution_and_revision_are_sealed_at_the_durable_decision() {
    let f = fixture::fixture().await;
    let c = f
        .coordinator(Some(Arc::new(InterruptDecision(AtomicBool::new(false)))))
        .await;
    let manifest = SnapshotManifest {
        id: "snapshot-canonical".into(),
        owner: owner(),
        label: "Control-only label".into(),
        entries: vec![],
    };
    let draft =
        ExtensionIntent::snapshot(manifest.clone(), "pending-operation", "extension-fixture")
            .unwrap();
    let request = request(&draft, "canonical-snapshot");
    let Execution::Pending { operation_id, .. } = c
        .execute(
            request.clone(),
            SnapshotWork {
                store: f.store.clone(),
                manifest: manifest.clone(),
            },
            &Verified,
        )
        .await
        .unwrap()
    else {
        panic!("must interrupt after decision")
    };
    let template =
        ExtensionIntent::snapshot(manifest.clone(), &operation_id, "extension-fixture").unwrap();
    let decision = || openmis_coordination::decision::DecisionInput {
        outcome: openmis_coordination::operation::Outcome::Commit,
        result_body: Some(template.result_body.clone()),
        result_identity: Some(template.result_identity.clone()),
        error_code: None,
        max_result_bytes: 65536,
    };
    // Repeating the original pre-decision template is idempotent and uses the
    // already durable timestamp, never a new clock observation.
    f.store
        .record_decision(&operation_id, 1, decision())
        .await
        .unwrap();
    let mut invalid = decision();
    let mut body: serde_json::Value =
        serde_json::from_str(invalid.result_body.as_ref().unwrap()).unwrap();
    body["value"]["created"]["at"] = json!("2000-01-01T00:00:00.000000Z");
    invalid.result_body = Some(body.to_string());
    assert!(matches!(
        f.store.record_decision(&operation_id, 1, invalid).await,
        Err(openmis_coordination::decision::DecisionError::Conflict)
    ));
    drop(c);
    let c = f.coordinator(None).await;
    let Execution::Resolved(proof) = c.resume_decided(&operation_id, &Verified).await.unwrap()
    else {
        panic!("must recover")
    };
    let receipt = f.publication.publish(proof).await.unwrap();
    let saved = f.store.file_snapshot(&manifest.id).await.unwrap().unwrap();
    let body: serde_json::Value =
        serde_json::from_str(receipt.result_body.as_ref().unwrap()).unwrap();
    assert_eq!(body["value"]["created"]["actor_id"], saved.actor_id);
    assert_eq!(body["value"]["created"]["at"], saved.at);
    assert_eq!(body["value"]["revision"], saved.revision);
    assert_eq!(saved.revision, operation_id);
    use openmis_contracts::Wire;
    openmis_contracts::dto::OperationResult::from_json(receipt.result_body.as_ref().unwrap())
        .unwrap();
    let Execution::Replay(replay) = c
        .execute(
            request,
            SnapshotWork {
                store: f.store.clone(),
                manifest,
            },
            &Verified,
        )
        .await
        .unwrap()
    else {
        panic!("must replay")
    };
    assert_eq!(replay.result_body, receipt.result_body);
    f.close().await;
}
