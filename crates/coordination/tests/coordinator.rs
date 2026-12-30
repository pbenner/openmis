#[path = "support/isolated.rs"]
mod isolated;
use openmis_coordination::{
    coordinator::{
        CommitResult, Coordinator, CoordinatorError, CoordinatorLimits, Execution, Mutation,
        MutationPlan, ResultVerifier, Validation, Verification, WriteSet,
    },
    operation::{OperationLimits, OperationRequest, OperationState, Outcome, RequestIdentity},
    participant::{ParticipantState, PgInventory, PgParticipantSettings},
    publication::{Publication, ReadLimits},
    storage_participant::{
        StorageChange, StorageError, StorageInventory, StorageSettings, StorageTree,
    },
};
use serde_json::json;
use sqlx::{
    ConnectOptions,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::{
    collections::BTreeMap,
    fs,
    io::Cursor,
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};
fn settings(suffix: &str) -> PgParticipantSettings {
    let get = |key| {
        std::env::var(format!("OPENMIS_PARTICIPANT_{suffix}_{key}"))
            .expect("Explicit participant fixture required")
    };
    PgParticipantSettings {
        resource: format!("postgres-{suffix}"),
        database_url: get("URL"),
        database: get("DATABASE"),
        role: get("ROLE"),
        system_identifier: get("SYSTEM_IDENTIFIER"),
        prepare_budget: 32,
        max_connections: 4,
        statement_timeout_seconds: 5,
    }
}
struct Change {
    id: String,
    calls: Arc<AtomicUsize>,
    abort: bool,
    reject_before_prepare: bool,
    storage: Option<StorageChange>,
    ordered: Option<(Vec<StorageTree>, Vec<StorageChange>)>,
}
impl Mutation for Change {
    fn databases(&self) -> Vec<String> {
        vec!["postgres-A".into(), "postgres-B".into()]
    }
    async fn validate(
        &mut self,
        validation: &mut Validation,
    ) -> Result<MutationPlan, CoordinatorError> {
        for resource in self.databases() {
            let before: i64 = sqlx::query_scalar(
                "SELECT amount FROM public.fixture_counter WHERE id=$1 FOR UPDATE",
            )
            .bind(&self.id)
            .fetch_one(validation.connection(&resource)?)
            .await
            .map_err(|_| CoordinatorError::Unavailable)?;
            if before != 0 {
                return Err(CoordinatorError::Precondition);
            }
        }
        let (trees, changes) = self.ordered.take().unwrap_or_default();
        Ok(MutationPlan {
            allocated_ids: vec![self.id.clone()],
            targets: vec![self.id.clone()],
            storage_trees: if trees.is_empty() {
                BTreeMap::new()
            } else {
                BTreeMap::from([("storage-main".into(), trees)])
            },
            publication_scopes: vec!["fixture:all".into()],
            storage: if !changes.is_empty() {
                BTreeMap::from([("storage-main".into(), changes)])
            } else {
                self.storage
                    .take()
                    .map(|change| BTreeMap::from([("storage-main".into(), vec![change])]))
                    .unwrap_or_default()
            },
        })
    }
    async fn apply(&mut self, writes: &mut WriteSet) -> Result<CommitResult, CoordinatorError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        for resource in self.databases() {
            sqlx::query("UPDATE public.fixture_counter SET amount=amount+1 WHERE id=$1")
                .bind(&self.id)
                .execute(writes.connection(&resource)?)
                .await
                .map_err(|_| CoordinatorError::Unavailable)?;
        }
        if self.abort {
            return Err(CoordinatorError::Business("fixture_rejected".into()));
        }
        Ok(CommitResult {
            body: json!({"kind":"entity","value":{"id":self.id}}).to_string(),
            identity: json!({"kind":"entity","id":self.id}),
        })
    }
    async fn before_prepare(&mut self, writes: &mut WriteSet) -> Result<(), CoordinatorError> {
        if self.reject_before_prepare {
            return Err(CoordinatorError::Precondition);
        }
        for resource in self.databases() {
            let value: i64 =
                sqlx::query_scalar("SELECT amount FROM public.fixture_counter WHERE id=$1")
                    .bind(&self.id)
                    .fetch_one(writes.connection(&resource)?)
                    .await
                    .map_err(|_| CoordinatorError::Unavailable)?;
            if value != 1 {
                return Err(CoordinatorError::Precondition);
            }
        }
        Ok(())
    }
}
struct Verifier {
    pools: Vec<sqlx::PgPool>,
    id: String,
    native: PathBuf,
    reject: AtomicBool,
}
impl ResultVerifier for Verifier {
    async fn verify(&self, verification: &Verification<'_>) -> Result<(), CoordinatorError> {
        if self.reject.load(Ordering::SeqCst) {
            return Err(CoordinatorError::Verification);
        }
        let expected = if verification.outcome == Outcome::Commit {
            1
        } else {
            0
        };
        for pool in &self.pools {
            let amount: i64 =
                sqlx::query_scalar("SELECT amount FROM public.fixture_counter WHERE id=$1")
                    .bind(&self.id)
                    .fetch_one(pool)
                    .await
                    .map_err(|_| CoordinatorError::Unavailable)?;
            if amount != expected {
                return Err(CoordinatorError::Verification);
            }
        }
        let expected = if verification.outcome == Outcome::Commit {
            b"new".as_slice()
        } else {
            b"original".as_slice()
        };
        if fs::read(&self.native).map_err(|_| CoordinatorError::Unavailable)? != expected {
            return Err(CoordinatorError::Verification);
        }
        Ok(())
    }
}
#[tokio::test]
async fn every_participant_resolves_once_but_success_waits_for_publication() {
    scenario(Scenario::Commit).await;
}
#[tokio::test]
async fn rejected_business_work_rolls_back_every_participant() {
    scenario(Scenario::RejectApply).await;
}
#[tokio::test]
async fn changed_preparation_preconditions_abort_all_effects() {
    scenario(Scenario::RejectBeforePrepare).await;
}
#[tokio::test]
async fn failed_verification_retains_commit_and_resume_does_not_repeat_business_work() {
    scenario(Scenario::RejectVerification).await;
}
#[tokio::test]
async fn accepted_job_finishes_during_handover_and_retained_journals_are_settled() {
    scenario(Scenario::DrainJob).await;
}
#[tokio::test]
async fn ordered_storage_commits_with_both_databases_and_its_receipts_allow_handover() {
    scenario(Scenario::OrderedDrain).await;
}
#[derive(Clone, Copy)]
enum Scenario {
    Commit,
    DrainJob,
    OrderedDrain,
    RejectApply,
    RejectBeforePrepare,
    RejectVerification,
}
async fn scenario(scenario: Scenario) {
    let abort = matches!(
        scenario,
        Scenario::RejectApply | Scenario::RejectBeforePrepare
    );
    let db = isolated::create().await;
    let id = format!(
        "coordinator-{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    let mut pools = Vec::new();
    for suffix in ["A", "B"] {
        let config = settings(suffix);
        let options: PgConnectOptions = config.database_url.parse().unwrap();
        let pool = PgPoolOptions::new()
            .max_connections(2)
            .connect_with(options.disable_statement_logging())
            .await
            .unwrap();
        sqlx::query("INSERT INTO public.fixture_counter(id,amount) VALUES($1,0)")
            .bind(&id)
            .execute(&pool)
            .await
            .unwrap();
        pools.push(pool);
    }
    let pg = PgInventory::connect(vec![settings("A"), settings("B")])
        .await
        .unwrap();
    let base = PathBuf::from(
        std::env::var("OPENMIS_STORAGE_TEST_ROOT")
            .expect("Explicit storage fixture output root required"),
    );
    assert!(base.is_absolute());
    fs::create_dir_all(&base).unwrap();
    let root = base.join(&id);
    fs::create_dir(&root).unwrap();
    for name in ["native", "state", "staging"] {
        let path = root.join(name);
        fs::create_dir(&path).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let ordered = matches!(scenario, Scenario::OrderedDrain);
    let relative = if ordered {
        "owner/existing"
    } else {
        "existing"
    };
    if ordered {
        fs::create_dir(root.join("native/owner")).unwrap();
    }
    let native = root.join("native").join(relative);
    fs::write(&native, b"original").unwrap();
    let config = StorageSettings {
        resource: "storage-main".into(),
        installation: db.installation.clone(),
        epoch: 1,
        committed_root: root.join("native"),
        state_root: root.join("state"),
        staging_root: root.join("staging"),
        max_file_bytes: 4096,
        max_changes: 8,
        max_concurrency: 4,
        owner_uid: rustix::process::geteuid().as_raw(),
        owner_gid: rustix::process::getegid().as_raw(),
        new_file_mode: 0o600,
        new_directory_mode: 0o700,
    };
    let mut alias = config.clone();
    alias.resource = "overlapping-root".into();
    assert!(matches!(
        StorageInventory::open(db.store.clone(), vec![config.clone(), alias], None).await,
        Err(StorageError::UnsafePath)
    ));
    let storage = StorageInventory::open(db.store.clone(), vec![config], None)
        .await
        .unwrap();
    assert!(matches!(
        StorageInventory::open(db.store.clone(), vec![], None).await,
        Err(StorageError::Invalid)
    ));
    let driver = storage.get("storage-main").unwrap();
    let (change, ordered_plan) = if ordered {
        fs::write(root.join("native/owner/incoming"), b"new").unwrap();
        let tree = driver.inspect_tree("owner", 64, 65536).await.unwrap();
        let versions = tree.entries();
        let changes = vec![
            StorageChange::Move {
                source: "owner/existing".into(),
                target: "owner/previous".into(),
                expected: versions["owner/existing"].clone(),
            },
            StorageChange::Move {
                source: "owner/incoming".into(),
                target: "owner/existing".into(),
                expected: versions["owner/incoming"].clone(),
            },
        ];
        (None, Some((vec![tree], changes)))
    } else {
        let expected = driver.inspect(relative).await.unwrap();
        let content = driver.stage(Cursor::new(b"new".to_vec())).await.unwrap();
        (
            Some(StorageChange::Put {
                path: relative.into(),
                expected,
                content,
            }),
            None,
        )
    };
    let coordinator = Coordinator::open(
        db.store.clone(),
        1,
        pg,
        storage,
        CoordinatorLimits {
            operations: OperationLimits {
                max_pending: 64,
                max_request_bytes: 4096,
                max_targets: 16,
            },
            max_active: 4,
            max_result_bytes: 4096,
        },
        None,
    )
    .await
    .unwrap();
    let request = OperationRequest {
        principal: "coordinator-fixture".into(),
        idempotency_key: format!("request-{id}"),
        identity: RequestIdentity {
            operation_id: "update_entity".into(),
            target: id.clone(),
            payload: json!({"id":id,"amount":1}),
            preconditions: BTreeMap::from([(id.clone(), "0".into())]),
        },
    };
    let calls = Arc::new(AtomicUsize::new(0));
    let verifier = Verifier {
        pools,
        id: id.clone(),
        native,
        reject: AtomicBool::new(matches!(scenario, Scenario::RejectVerification)),
    };
    let queue = openmis_coordination::jobs::JobQueue::new(
        db.store.clone(),
        openmis_coordination::jobs::JobLimits {
            max_pending: 64,
            max_running: 4,
            max_request_bytes: 4096,
            lease_seconds: 60,
        },
    )
    .unwrap();
    let (claim, handover) = if matches!(scenario, Scenario::DrainJob | Scenario::OrderedDrain) {
        queue.submit(request.clone()).await.unwrap();
        let h = db
            .store
            .request_handover(openmis_coordination::handover::HandoverRequest {
                target_family: openmis_coordination::handover::Family::Openbis,
                expected_epoch: 1,
                compatibility_report_id: "drain-component".into(),
            })
            .await
            .unwrap();
        let claim = queue
            .claim(1, "draining-worker", &["update_entity".into()])
            .await
            .unwrap()
            .unwrap();
        (Some(claim), Some(h))
    } else {
        (None, None)
    };
    let mutation = Change {
        id: id.clone(),
        calls: calls.clone(),
        abort: matches!(scenario, Scenario::RejectApply),
        reject_before_prepare: matches!(scenario, Scenario::RejectBeforePrepare),
        storage: change,
        ordered: ordered_plan,
    };
    let mut result = if let Some(claim) = &claim {
        coordinator
            .execute_job(claim, mutation, &verifier)
            .await
            .unwrap()
    } else {
        coordinator
            .execute(request.clone(), mutation, &verifier)
            .await
            .unwrap()
    };
    if matches!(scenario, Scenario::RejectVerification) {
        let Execution::Pending {
            operation_id,
            error: CoordinatorError::Verification,
        } = result
        else {
            panic!("Failed verification must retain recovery state");
        };
        let pending = db
            .store
            .operation_for("coordinator-fixture", &operation_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(pending.state, OperationState::Recovering);
        assert_eq!(pending.decision, Some(Outcome::Commit));
        assert!(pending.result_body.is_none());
        verifier.reject.store(false, Ordering::SeqCst);
        result = coordinator
            .resume_decided(&operation_id, &verifier)
            .await
            .unwrap();
    }
    let Execution::Resolved(proof) = result else {
        panic!("Fresh work must be resolved")
    };
    if let Some(claim) = &claim {
        assert_eq!(
            proof.operation_id(),
            claim.id(),
            "Public tracking identity must survive native admission"
        );
    }
    let op = db
        .store
        .operation_for("coordinator-fixture", proof.operation_id())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        op.state,
        if abort {
            OperationState::Aborting
        } else {
            OperationState::Committing
        }
    );
    assert!(op.result_body.is_none());
    assert_eq!(
        proof.outcome(),
        if abort {
            Outcome::Abort
        } else {
            Outcome::Commit
        }
    );
    assert!(
        db.store
            .participants(&op.id, 1)
            .await
            .unwrap()
            .iter()
            .all(|p| p.state()
                == if abort {
                    ParticipantState::Aborted
                } else {
                    ParticipantState::Committed
                })
    );
    if abort {
        let mut conflicting = request.clone();
        conflicting.idempotency_key.push_str("-other");
        assert!(matches!(
            coordinator
                .execute(
                    conflicting,
                    Change {
                        id: id.clone(),
                        calls: calls.clone(),
                        abort: false,
                        reject_before_prepare: false,
                        storage: None,
                        ordered: None,
                    },
                    &verifier
                )
                .await,
            Err(CoordinatorError::Conflict)
        ));
    }
    let replay = coordinator
        .execute(
            request,
            Change {
                id,
                calls: calls.clone(),
                abort,
                reject_before_prepare: false,
                storage: None,
                ordered: None,
            },
            &verifier,
        )
        .await
        .unwrap();
    let Execution::Replay(replay) = replay else {
        panic!("Duplicate request must not execute")
    };
    assert_eq!(replay.id, op.id);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    let publication = Publication::new(
        db.store.clone(),
        ReadLimits {
            max_resources: 32,
            max_response_bytes: 4096,
            max_active_reads: 4,
            max_wait: Duration::ZERO,
            poll_interval: Duration::from_millis(10),
            deadline: Duration::from_secs(2),
        },
    )
    .unwrap();
    let terminal = publication.publish(proof).await.unwrap();
    assert_eq!(
        terminal.state,
        if abort {
            OperationState::Failed
        } else {
            OperationState::Completed
        }
    );
    assert_eq!(terminal.result_body.is_some(), !abort);
    if ordered {
        assert_eq!(
            fs::read(root.join("native/owner/previous")).unwrap(),
            b"original"
        );
        assert!(!root.join("native/owner/incoming").exists());
    }
    let remaining:i64=sqlx::query_scalar("SELECT (SELECT count(*) FROM openmis_control.resource_write WHERE operation_id=$1)+(SELECT count(*) FROM openmis_control.storage_claim WHERE operation_id=$1)+(SELECT count(*) FROM openmis_control.publication_barrier WHERE operation_id=$1)")
        .bind(&op.id).fetch_one(&db.admin).await.unwrap();
    assert_eq!(remaining, 0);
    if let Some(claim) = &claim {
        queue.finish(claim).await.unwrap();
        assert!(
            db.store
                .handover_blockers(&handover.unwrap().id)
                .await
                .unwrap()
                .is_empty()
        );
        use openmis_coordination::fencing::{
            FenceInventory, StorageFenceRoots, WorkerKind, WorkerTarget,
        };
        let inventory = FenceInventory {
            databases: vec![],
            workers: vec![WorkerTarget {
                resource: "storage-main".into(),
                container_id: "a".repeat(64),
                kind: WorkerKind::Storage,
                writable_roots: vec![root.clone()],
                storage: Some(StorageFenceRoots {
                    native: root.join("native"),
                    state: root.join("state"),
                    staging: root.join("staging"),
                }),
            }],
        };
        assert!(
            db.store
                .inspect_storage_settlement(&inventory)
                .await
                .unwrap()
                .is_empty()
        );
        let orphan = root.join("state/unknown-journal");
        fs::write(&orphan, b"retained pending evidence").unwrap();
        assert_eq!(
            db.store
                .inspect_storage_settlement(&inventory)
                .await
                .unwrap()[0]
                .check,
            "storage-journal:storage-main"
        );
        assert_eq!(fs::read(&orphan).unwrap(), b"retained pending evidence");
        fs::remove_file(orphan).unwrap();
        assert!(
            db.store
                .inspect_storage_settlement(&inventory)
                .await
                .unwrap()
                .is_empty()
        );
    }
    db.admin.close().await;
    db.store.close().await;
}
