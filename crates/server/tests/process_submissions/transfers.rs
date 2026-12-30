//! Controlled participant tests for dataset transfer provenance; these do not
//! substitute for physical-upload native compatibility tests.
use super::*;
use openmis_coordination::{
    control::ControlStore,
    coordinator::{
        CommitResult, CoordinatorError, Mutation, MutationPlan, ResultVerifier, Validation,
        Verification, WriteSet,
    },
    operation::Outcome,
    transfers::{Create, Owner, PublicationIntent, PublishedKind, PublishedResource, Transfer},
};
use openmis_domain::transfer::{FileInput, Limits, Manifest, State};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Case {
    Commit,
    Missing,
    WrongContext,
    WrongResult,
    HeadChanged,
    Recovery,
}
struct Upload {
    store: ControlStore,
    transfer: Transfer,
    submission: SubmissionIntent,
    case: Case,
}
impl Mutation for Upload {
    fn databases(&self) -> Vec<String> {
        vec!["fixture".into()]
    }
    async fn validate(&mut self, _: &mut Validation) -> Result<MutationPlan, CoordinatorError> {
        let target = format!("transfer:{}", self.transfer.id);
        Ok(MutationPlan {
            allocated_ids: vec![self.submission.entity_id.clone()],
            targets: vec![target.clone()],
            publication_scopes: vec![target],
            storage: BTreeMap::new(),
            storage_trees: BTreeMap::new(),
        })
    }
    async fn apply(&mut self, w: &mut WriteSet) -> Result<CommitResult, CoordinatorError> {
        sqlx::query("INSERT INTO public.guidance_counter(id) VALUES($1)")
            .bind(&self.submission.entity_id)
            .execute(w.connection("fixture")?)
            .await
            .map_err(|_| CoordinatorError::Unavailable)?;
        self.store
            .bind_transfer_operation(w.operation_id(), w.epoch(), 1002)
            .await
            .map_err(|_| CoordinatorError::Invalid)?;
        if self.case != Case::Missing {
            let mut submission = self.submission.clone();
            if self.case == Case::WrongContext {
                submission.context.node_id = "other".into();
            }
            if self.case == Case::WrongResult {
                submission.entity_id.push_str("-other");
            }
            self.store
                .stage_process_submission(w.operation_id(), w.epoch(), &submission)
                .await
                .map_err(|_| CoordinatorError::Business("invalid_submission".into()))?;
        }
        let resources = vec![PublishedResource {
            kind: PublishedKind::Dataset,
            id: self.submission.entity_id.clone(),
        }];
        self.store
            .stage_transfer_publication(
                w.operation_id(),
                w.epoch(),
                &PublicationIntent {
                    transfer_id: self.transfer.id.clone(),
                    resources: resources.clone(),
                    format: "guided-upload-fixture/1".into(),
                    verification: json!({"dataset_id":self.submission.entity_id}),
                },
            )
            .await
            .map_err(|_| CoordinatorError::Invalid)?;
        let t = &self.transfer;
        let body = json!({"kind":"transfer","value":{"id":t.id,"revision":t.manifest_revision,"target":t.identity["target"],"state":"committed","chunk_bytes":8388608,"files":[{"file_key":"empty","logical_path":"empty.txt","size_bytes":"0","first_chunk_index":"0","chunk_count":"0","sha256":checksum()}],"received_chunks":"0","expires_at":"1970-01-01T00:18:20Z","operation_id":w.operation_id(),"published_resources":resources}});
        Ok(CommitResult {
            body: body.to_string(),
            identity: json!({"kind":"transfer","id":t.id}),
        })
    }
    async fn before_prepare(&mut self, _: &mut WriteSet) -> Result<(), CoordinatorError> {
        if self.case == Case::HeadChanged {
            support::change_head(&self.store, &self.submission.context.process_id).await;
        }
        Ok(())
    }
}
struct UploadVerifier {
    store: ControlStore,
    pool: sqlx::PgPool,
}
impl ResultVerifier for UploadVerifier {
    async fn verify(&self, v: &Verification<'_>) -> Result<(), CoordinatorError> {
        let intent = self
            .store
            .transfer_publication_intent(&v.operation.id)
            .await
            .map_err(|_| CoordinatorError::Unavailable)?;
        if let Some(intent) = intent {
            let found: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM public.guidance_counter WHERE id=$1)",
            )
            .bind(
                intent.verification["dataset_id"]
                    .as_str()
                    .ok_or(CoordinatorError::Verification)?,
            )
            .fetch_one(&self.pool)
            .await
            .map_err(|_| CoordinatorError::Unavailable)?;
            if found != (v.outcome == Outcome::Commit) {
                return Err(CoordinatorError::Verification);
            }
        } else if v.outcome == Outcome::Commit {
            return Err(CoordinatorError::Verification);
        }
        Ok(())
    }
}
fn checksum() -> String {
    format!("{:x}", Sha256::digest([]))
}
pub async fn cases(store: &ControlStore, publication: &Publication) {
    let process = support::dataset_process(store).await;
    let context: SubmissionContext = serde_json::from_value(json!({"process_id":process["id"],"process_revision":process["revision"],"node_id":"measure","binding_role":"output","binding":process["steps"][0]["outputs"][0]})).unwrap();
    let verifier = UploadVerifier {
        store: store.clone(),
        pool: support::participant_pool().await,
    };
    let admin = support::admin().await;
    for case in [
        Case::Commit,
        Case::Missing,
        Case::WrongContext,
        Case::WrongResult,
        Case::HeadChanged,
        Case::Recovery,
    ] {
        let manifest = Manifest::build(
            vec![FileInput {
                file_key: "empty".into(),
                logical_path: "empty.txt".into(),
                size_bytes: 0,
            }],
            Limits {
                max_files: 1,
                max_total_bytes: 1,
                max_manifest_bytes: 65536,
            },
        )
        .unwrap();
        let identity = json!({"target":{"kind":"dataset_registration","owner":{"kind":"objects","id":"owner"},"type_code":"QUALITY_SPECIMEN","properties":{},"process_context":context},"files":[{"file_key":"empty","logical_path":"empty.txt","size_bytes":"0"}]});
        let t = store
            .create_transfer(Create {
                principal: "guidance-fixture-actor",
                key: &format!("guided-transfer-{case:?}"),
                identity: &identity,
                manifest: &manifest,
                owner: &Owner {
                    kind: "objects".into(),
                    id: "owner".into(),
                },
                resource: "fixture-storage",
                now: 1000,
                lifetime_seconds: 100,
                epoch: 1,
                max_pending: 100,
            })
            .await
            .unwrap();
        store
            .seal_transfer(
                &t.principal,
                &t.id,
                &t.manifest_revision,
                &BTreeMap::from([("empty".into(), checksum())]),
                1001,
                1,
            )
            .await
            .unwrap();
        let head = store
            .process_definition(&context.process_id, None)
            .await
            .unwrap();
        let submission = SubmissionIntent {
            context: context.clone(),
            observed_head_revision: head.revision,
            entity_kind: "datasets".into(),
            entity_id: format!("dataset-{}", t.id),
            entity_revision: "fixture-revision:1".into(),
        };
        let request = support::request(
            "finalize_transfer",
            &format!("transfer:{}", t.id),
            json!({"manifest_revision":t.manifest_revision,"file_checksums":[{"file_key":"empty","sha256":checksum()}]}),
            None,
        );
        let work = || Upload {
            store: store.clone(),
            transfer: t.clone(),
            submission: submission.clone(),
            case,
        };
        let coordinator = coordinator(store.clone(), case == Case::Recovery).await;
        let proof = match coordinator
            .execute(request.clone(), work(), &verifier)
            .await
            .unwrap()
        {
            Execution::Resolved(proof) => proof,
            Execution::Pending { operation_id, .. } if case == Case::Recovery => {
                let count: i64 = sqlx::query_scalar(
                    "SELECT count(*) FROM openmis_control.process_submission WHERE operation_id=$1",
                )
                .bind(&operation_id)
                .fetch_one(&admin)
                .await
                .unwrap();
                assert_eq!(count, 0);
                assert_eq!(
                    store
                        .transfer_published_resources(&t.principal, &t.id)
                        .await
                        .unwrap(),
                    None
                );
                support::change_head(store, &context.process_id).await;
                let Execution::Resolved(proof) = coordinator
                    .resume_decided(&operation_id, &verifier)
                    .await
                    .unwrap()
                else {
                    panic!("recovery must resolve")
                };
                proof
            }
            _ => panic!("unexpected execution for {case:?}"),
        };
        assert_eq!(
            store.transfer(&t.principal, &t.id).await.unwrap().state,
            State::Publishing
        );
        let receipt = publication.publish(proof).await.unwrap();
        let success = matches!(case, Case::Commit | Case::Recovery);
        assert_eq!(
            receipt.state,
            if success {
                OperationState::Completed
            } else {
                OperationState::Failed
            },
            "{case:?}"
        );
        assert_eq!(
            store.transfer(&t.principal, &t.id).await.unwrap().state,
            if success {
                State::Committed
            } else {
                State::Failed
            }
        );
        let rows:Vec<(String,String,String)>=sqlx::query_as("SELECT entity_kind,entity_id,process_revision FROM openmis_control.process_submission WHERE operation_id=$1").bind(&receipt.id).fetch_all(&admin).await.unwrap();
        assert_eq!(
            rows,
            if success {
                vec![(
                    "datasets".into(),
                    submission.entity_id.clone(),
                    context.process_revision.clone(),
                )]
            } else {
                vec![]
            }
        );
        let exists: bool =
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM public.guidance_counter WHERE id=$1)")
                .bind(&submission.entity_id)
                .fetch_one(&verifier.pool)
                .await
                .unwrap();
        assert_eq!(exists, success, "{case:?}");
        assert!(matches!(
            coordinator
                .execute(request, work(), &verifier)
                .await
                .unwrap(),
            Execution::Replay(_)
        ));
    }
    verifier.pool.close().await;
    admin.close().await;
}
