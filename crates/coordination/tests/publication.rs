#[path = "support/generation.rs"]
#[allow(
    dead_code,
    reason = "Incident helpers are exercised by the fenced recovery executable."
)]
mod generation;
#[path = "support/mutation.rs"]
mod mutation;
#[path = "support/process_fixture.rs"]
mod process_fixture;
use generation::Generation;
use mutation::{Verifier, Work};
use openmis_coordination::{
    coordinator::{
        Coordinator, CoordinatorError, CoordinatorEvent, CoordinatorLimits, CoordinatorObserver,
        CoordinatorPoint, Execution, ResultVerifier, Verification,
    },
    operation::{OperationLimits, OperationRequest, OperationState, RequestIdentity},
    participant::PgInventory,
    publication::{
        CommittedFiles, FileReadSettings, FileSelection, Publication, PublicationError, ReadKind,
        ReadLimits,
    },
    recovery::Recovery,
    storage_participant::{StorageChange, StorageInventory},
};
use serde_json::json;
use std::{
    collections::BTreeMap,
    fs,
    io::Cursor,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

struct InterruptOnce(&'static str, AtomicBool);
struct CancelAt {
    point: CoordinatorPoint,
    store: openmis_coordination::control::ControlStore,
    principal: String,
    interrupt: bool,
    observed: AtomicBool,
}
impl CoordinatorObserver for CancelAt {
    fn reached(&self, event: &CoordinatorEvent<'_>) -> Result<(), CoordinatorError> {
        if event.point != self.point || self.observed.swap(true, Ordering::SeqCst) {
            return Ok(());
        }
        tokio::task::block_in_place(|| {
            tokio::runtime::Handle::current().block_on(async {
                let record = self
                    .store
                    .operation_for(&self.principal, event.operation_id)
                    .await
                    .unwrap()
                    .unwrap();
                let result = self
                    .store
                    .request_cancellation(
                        openmis_coordination::cancellation::CancellationRequest {
                            principal: self.principal.clone(),
                            administrator: false,
                            target: record.id.clone(),
                            expected_revision: record.revision,
                            idempotency_key: format!("cancel-native-{}", record.id),
                            reason: None,
                        },
                        OperationLimits {
                            max_pending: 64,
                            max_request_bytes: 4096,
                            max_targets: 8,
                        },
                    )
                    .await;
                if self.point == CoordinatorPoint::DecisionCommitted {
                    assert!(matches!(
                        result,
                        Err(openmis_coordination::cancellation::CancellationError::TooLate)
                    ));
                } else {
                    result.unwrap();
                }
            })
        });
        if self.interrupt {
            Err(CoordinatorError::Interrupted)
        } else {
            Ok(())
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancellation_publishes_only_after_native_cleanup_and_survives_fenced_recovery() {
    for (point, interrupt) in [
        (CoordinatorPoint::IntentDurable, false),
        (CoordinatorPoint::BeforeDecision, false),
        (CoordinatorPoint::DecisionCommitted, false),
        (CoordinatorPoint::BeforeDecision, true),
    ] {
        let g = Generation::create().await;
        let observer = Arc::new(CancelAt {
            point,
            store: g.store.clone(),
            principal: g.old.clone(),
            interrupt,
            observed: AtomicBool::new(false),
        });
        let (coordinator, work, request) = setup(&g, Some(observer.clone())).await;
        let calls = work.calls.clone();
        let publication = Publication::new(g.store.clone(), limits()).unwrap();
        let result = coordinator
            .execute(request, work, &Verifier(&g))
            .await
            .unwrap();
        assert!(observer.observed.load(Ordering::SeqCst));
        let proof = if interrupt {
            let Execution::Pending { operation_id, .. } = result else {
                panic!("interruption must remain pending")
            };
            assert!(matches!(
                publication
                    .read_json(ReadKind::Record, vec![g.old.clone()], || snapshot(&g))
                    .await,
                Err(PublicationError::Unavailable)
            ));
            drop(coordinator);
            g.fence().await;
            let storage = StorageInventory::open(g.store.clone(), vec![g.storage(2)], None)
                .await
                .unwrap();
            let recovery = Recovery::open(
                g.store.clone(),
                2,
                vec![g.recovery("A"), g.recovery("B")],
                storage,
                2,
                None,
            )
            .await
            .unwrap();
            let Execution::Resolved(proof) = recovery
                .recover(&operation_id, &Verifier(&g))
                .await
                .unwrap()
            else {
                panic!("fenced cancellation must resolve")
            };
            proof
        } else {
            let Execution::Resolved(proof) = result else {
                panic!("active operation must resolve")
            };
            drop(coordinator);
            proof
        };
        let id = proof.operation_id().to_owned();
        let before = g.store.operation_for(&g.old, &id).await.unwrap().unwrap();
        assert!(!before.state.terminal());
        assert!(before.result_body.is_none());
        let record = publication.publish(proof).await.unwrap();
        assert_eq!(
            record.state,
            if point == CoordinatorPoint::DecisionCommitted {
                OperationState::Completed
            } else {
                OperationState::Cancelled
            }
        );
        if point != CoordinatorPoint::DecisionCommitted {
            assert_eq!(record.error_code.as_deref(), Some("cancelled"));
        }
        assert_eq!(
            calls.load(Ordering::SeqCst),
            usize::from(point != CoordinatorPoint::IntentDurable)
        );
        let commit = point == CoordinatorPoint::DecisionCommitted;
        assert_eq!(g.read("A").await, i64::from(commit));
        assert_eq!(g.read("B").await, i64::from(commit));
        assert_eq!(
            fs::read(g.roots.native.join("existing")).unwrap(),
            if commit {
                b"new".as_slice()
            } else {
                b"original".as_slice()
            }
        );
        if !interrupt {
            g.fence().await;
        }
        g.close().await;
    }
}
impl CoordinatorObserver for InterruptOnce {
    fn reached(&self, event: &CoordinatorEvent<'_>) -> Result<(), CoordinatorError> {
        if event.point == CoordinatorPoint::ParticipantResolved
            && event.resource == Some(self.0)
            && !self.1.swap(true, Ordering::SeqCst)
        {
            return Err(CoordinatorError::Interrupted);
        }
        Ok(())
    }
}
fn limits() -> ReadLimits {
    ReadLimits {
        max_resources: 32,
        max_response_bytes: 4096,
        max_active_reads: 4,
        max_wait: Duration::from_millis(40),
        poll_interval: Duration::from_millis(10),
        deadline: Duration::from_secs(2),
    }
}
async fn setup(
    g: &Generation,
    observer: Option<Arc<dyn CoordinatorObserver>>,
) -> (Coordinator, Work, OperationRequest) {
    setup_record(g, &g.old, "existing", observer).await
}
async fn setup_record(
    g: &Generation,
    id: &str,
    path: &str,
    observer: Option<Arc<dyn CoordinatorObserver>>,
) -> (Coordinator, Work, OperationRequest) {
    let storage = StorageInventory::open(g.store.clone(), vec![g.storage(1)], None)
        .await
        .unwrap();
    let driver = storage.get("storage-main").unwrap();
    let content = driver.stage(Cursor::new(b"new".to_vec())).await.unwrap();
    let expected = driver.inspect(path).await.unwrap();
    let work = Work {
        id: id.into(),
        storage: Some(StorageChange::Put {
            path: path.into(),
            expected,
            content,
        }),
        calls: Arc::new(AtomicUsize::new(0)),
    };
    let pg = PgInventory::connect(vec![g.native("A"), g.native("B")])
        .await
        .unwrap();
    let coordinator = Coordinator::open(
        g.store.clone(),
        1,
        pg,
        storage,
        CoordinatorLimits {
            operations: OperationLimits {
                max_pending: 64,
                max_request_bytes: 4096,
                max_targets: 8,
            },
            max_active: 2,
            max_result_bytes: 4096,
        },
        observer,
    )
    .await
    .unwrap();
    let request = OperationRequest {
        principal: g.old.clone(),
        idempotency_key: format!("publication-{id}"),
        identity: RequestIdentity {
            operation_id: "update_entity".into(),
            target: id.into(),
            payload: json!({"value":1}),
            preconditions: BTreeMap::new(),
        },
    };
    (coordinator, work, request)
}
async fn snapshot(g: &Generation) -> Result<serde_json::Value, PublicationError> {
    Ok(
        json!({"a":g.read("A").await,"b":g.read("B").await,"file":String::from_utf8(fs::read(g.roots.native.join("existing")).unwrap()).unwrap()}),
    )
}
#[tokio::test]
async fn all_consumers_wait_for_complete_publication_and_downloads_keep_the_old_inode() {
    for interrupted in ["postgres-A", "postgres-B", "storage-main"] {
        let g = Generation::create().await;
        let (coordinator, work, request) = setup(
            &g,
            Some(Arc::new(InterruptOnce(interrupted, AtomicBool::new(false)))),
        )
        .await;
        let publication = Publication::new(g.store.clone(), limits()).unwrap();
        let files = CommittedFiles::open(
            g.store.clone(),
            FileReadSettings {
                resource: "storage-main".into(),
                root: g.roots.native.clone(),
                max_file_bytes: 4096,
                max_open_files: 2,
                max_lifetime: Duration::from_secs(30),
                chunk_deadline: Duration::from_secs(2),
            },
        )
        .await
        .unwrap();
        let version = files.inspect("existing").await.unwrap();
        let mut pinned = publication
            .pin_download(vec![g.old.clone()], &files, || async {
                Ok(FileSelection {
                    path: "existing".into(),
                    version: version.clone(),
                })
            })
            .await
            .unwrap();
        assert_eq!(pinned.read_chunk(0, 3).await.unwrap(), b"ori");
        let Execution::Pending { operation_id, .. } = coordinator
            .execute(request, work, &Verifier(&g))
            .await
            .unwrap()
        else {
            panic!("fixture interruption required")
        };
        let calls = AtomicUsize::new(0);
        for kind in [
            ReadKind::Record,
            ReadKind::History,
            ReadKind::Relationships,
            ReadKind::Search,
        ] {
            let resources = if kind == ReadKind::Search {
                vec!["fixture:all".into()]
            } else {
                vec![g.old.clone()]
            };
            let blocked = publication
                .read_json(kind, resources, || async {
                    calls.fetch_add(1, Ordering::SeqCst);
                    snapshot(&g).await
                })
                .await;
            assert!(matches!(blocked, Err(PublicationError::Unavailable)));
        }
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert!(matches!(
            publication
                .pin_download(vec![g.old.clone()], &files, || async {
                    Ok(FileSelection {
                        path: "existing".into(),
                        version: version.clone(),
                    })
                })
                .await,
            Err(PublicationError::Unavailable)
        ));
        let Execution::Resolved(proof) = coordinator
            .resume_decided(&operation_id, &Verifier(&g))
            .await
            .unwrap()
        else {
            panic!("existing COMMIT must resolve")
        };
        assert!(matches!(
            publication
                .read_json(ReadKind::Record, vec![g.old.clone()], || snapshot(&g))
                .await,
            Err(PublicationError::Unavailable)
        ));
        let completed = publication.publish(proof).await.unwrap();
        assert_eq!(completed.state, OperationState::Completed);
        assert!(completed.result_body.is_some());
        for kind in [
            ReadKind::Record,
            ReadKind::History,
            ReadKind::Relationships,
            ReadKind::Search,
        ] {
            let bytes = publication
                .read_json(kind, vec![g.old.clone(), "fixture:all".into()], || {
                    snapshot(&g)
                })
                .await
                .unwrap();
            assert_eq!(
                serde_json::from_slice::<serde_json::Value>(&bytes).unwrap(),
                json!({"a":1,"b":1,"file":"new"})
            );
        }
        assert_eq!(pinned.read_chunk(3, 64).await.unwrap(), b"ginal");
        let version = files.inspect("existing").await.unwrap();
        let mut current = publication
            .pin_download(vec![g.old.clone()], &files, || async {
                Ok(FileSelection {
                    path: "existing".into(),
                    version,
                })
            })
            .await
            .unwrap();
        assert_eq!(current.read_chunk(0, 64).await.unwrap(), b"new");
        assert!(matches!(
            publication
                .pin_download(vec![g.old.clone()], &files, || async {
                    Ok(FileSelection {
                        path: "existing".into(),
                        version: current.version().clone(),
                    })
                })
                .await,
            Err(PublicationError::Capacity)
        ));
        assert!(matches!(
            current.read_chunk(0, 65_537).await,
            Err(PublicationError::Invalid)
        ));
        drop(coordinator);
        g.fence().await;
        assert!(!g.fixture.engine(&["start", &g.fixture.id]).status.success());
        g.close().await;
    }
}
#[tokio::test]
async fn version_recheck_rejects_a_read_even_when_the_entire_write_finishes_during_it() {
    let g = Generation::create().await;
    let (coordinator, work, request) = setup(&g, None).await;
    let publication = Publication::new(g.store.clone(), limits()).unwrap();
    let result = publication
        .read_json(ReadKind::Search, vec!["fixture:all".into()], || async {
            let before = g.read("A").await;
            let Execution::Resolved(proof) = coordinator
                .execute(request, work, &Verifier(&g))
                .await
                .unwrap()
            else {
                panic!("fixture must resolve")
            };
            publication.publish(proof).await.unwrap();
            Ok(json!({"a":before,"b":g.read("B").await}))
        })
        .await;
    assert!(matches!(result, Err(PublicationError::Unavailable)));
    let mut budget = limits();
    budget.max_active_reads = 1;
    let single = Publication::new(g.store.clone(), budget).unwrap();
    single
        .read_json(ReadKind::Record, vec![g.old.clone()], || async {
            assert!(matches!(
                single
                    .read_json(ReadKind::Record, vec![g.old.clone()], || snapshot(&g))
                    .await,
                Err(PublicationError::Capacity)
            ));
            snapshot(&g).await
        })
        .await
        .unwrap();
    assert!(matches!(
        publication
            .read_json(ReadKind::Record, vec![g.old.clone()], || async {
                Ok(json!({"large":"x".repeat(5000)}))
            })
            .await,
        Err(PublicationError::Capacity)
    ));
    assert!(matches!(
        publication
            .read_json(ReadKind::Record, vec![g.old.clone()], || async {
                std::future::pending::<Result<serde_json::Value, PublicationError>>().await
            })
            .await,
        Err(PublicationError::Unavailable)
    ));
    drop(coordinator);
    g.fence().await;
    g.close().await;
}

#[tokio::test]
async fn failed_receipt_update_rolls_back_barrier_and_claim_release() {
    let g = Generation::create().await;
    let (coordinator, work, request) = setup(&g, None).await;
    let publication = Publication::new(g.store.clone(), limits()).unwrap();
    let Execution::Resolved(proof) = coordinator
        .execute(request, work, &Verifier(&g))
        .await
        .unwrap()
    else {
        panic!("fixture must resolve")
    };
    let id = proof.operation_id().to_owned();
    let mut admin = g.control_connection().await;
    let before = control_snapshot(&mut admin).await;
    sqlx::raw_sql("CREATE FUNCTION openmis_control.fixture_reject_receipt() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN IF NEW.state='completed' THEN RAISE EXCEPTION 'injected receipt failure'; END IF; RETURN NEW; END $$; CREATE TRIGGER fixture_receipt_guard BEFORE UPDATE ON openmis_control.operation FOR EACH ROW EXECUTE FUNCTION openmis_control.fixture_reject_receipt()")
        .execute(&mut admin).await.unwrap();
    assert!(matches!(
        publication.publish(proof).await,
        Err(PublicationError::Unavailable)
    ));
    assert_eq!(before, control_snapshot(&mut admin).await);
    let record = g.store.operation_for(&g.old, &id).await.unwrap().unwrap();
    assert_eq!(record.state, OperationState::Committing);
    assert!(record.result_body.is_none());
    assert!(matches!(
        publication
            .read_json(ReadKind::Record, vec![g.old.clone()], || snapshot(&g))
            .await,
        Err(PublicationError::Unavailable)
    ));
    sqlx::raw_sql("DROP TRIGGER fixture_receipt_guard ON openmis_control.operation; DROP FUNCTION openmis_control.fixture_reject_receipt()")
        .execute(&mut admin).await.unwrap();
    let Execution::Resolved(proof) = coordinator
        .resume_decided(&id, &Verifier(&g))
        .await
        .unwrap()
    else {
        panic!("existing COMMIT must resolve")
    };
    assert_eq!(
        publication.publish(proof).await.unwrap().state,
        OperationState::Completed
    );
    drop(coordinator);
    g.fence().await;
    g.close().await;
}
async fn control_snapshot(connection: &mut sqlx::PgConnection) -> serde_json::Value {
    sqlx::query_scalar("SELECT jsonb_build_object('barriers',(SELECT count(*) FROM openmis_control.publication_barrier),'versions',(SELECT sum(version) FROM openmis_control.publication_version),'writers',(SELECT count(*) FROM openmis_control.resource_write),'paths',(SELECT count(*) FROM openmis_control.storage_claim))").fetch_one(connection).await.unwrap()
}
struct OtherVerifier<'a> {
    generation: &'a Generation,
    id: &'a str,
    path: &'a str,
}
impl ResultVerifier for OtherVerifier<'_> {
    async fn verify(&self, _v: &Verification<'_>) -> Result<(), CoordinatorError> {
        for suffix in ["A", "B"] {
            let mut connection = generation::connect(&self.generation.url(suffix, false)).await;
            let amount: i64 =
                sqlx::query_scalar("SELECT amount FROM public.fixture_counter WHERE id=$1")
                    .bind(self.id)
                    .fetch_one(&mut connection)
                    .await
                    .map_err(|_| CoordinatorError::Unavailable)?;
            if amount != 1 {
                return Err(CoordinatorError::Verification);
            }
        }
        if fs::read(self.generation.roots.native.join(self.path)).unwrap() != b"new" {
            return Err(CoordinatorError::Verification);
        }
        Ok(())
    }
}
#[tokio::test]
async fn distinct_writes_share_a_query_barrier_without_serializing_their_native_work() {
    let g = Generation::create().await;
    let second = format!("{}-second", g.old);
    for suffix in ["A", "B"] {
        let mut connection = generation::connect(&g.url(suffix, false)).await;
        sqlx::query("INSERT INTO public.fixture_counter(id,amount) VALUES($1,0)")
            .bind(&second)
            .execute(&mut connection)
            .await
            .unwrap();
    }
    fs::write(g.roots.native.join("second"), b"original").unwrap();
    let (first, a, request_a) = setup(&g, None).await;
    let (other, b, request_b) = setup_record(&g, &second, "second", None).await;
    let verifier = OtherVerifier {
        generation: &g,
        id: &second,
        path: "second",
    };
    let first_verifier = Verifier(&g);
    let (a, b) = tokio::join!(
        first.execute(request_a, a, &first_verifier),
        other.execute(request_b, b, &verifier)
    );
    let Execution::Resolved(a) = a.unwrap() else {
        panic!("first write must resolve")
    };
    let Execution::Resolved(b) = b.unwrap() else {
        panic!("second write must resolve without waiting for first publication")
    };
    let publication = Publication::new(g.store.clone(), limits()).unwrap();
    publication.publish(a).await.unwrap();
    publication
        .read_json(ReadKind::Record, vec![g.old.clone()], || snapshot(&g))
        .await
        .unwrap();
    assert!(matches!(
        publication
            .read_json(ReadKind::Search, vec!["fixture:all".into()], || snapshot(
                &g
            ))
            .await,
        Err(PublicationError::Unavailable)
    ));
    publication.publish(b).await.unwrap();
    publication
        .read_json(ReadKind::Search, vec!["fixture:all".into()], || {
            snapshot(&g)
        })
        .await
        .unwrap();
    drop(first);
    drop(other);
    g.fence().await;
    g.close().await;
}

#[tokio::test]
async fn publication_rejects_an_old_epoch_and_requires_new_fenced_resolution() {
    let g = Generation::create().await;
    let (coordinator, work, request) = setup(&g, None).await;
    let publication = Publication::new(g.store.clone(), limits()).unwrap();
    let Execution::Resolved(proof) = coordinator
        .execute(request, work, &Verifier(&g))
        .await
        .unwrap()
    else {
        panic!("fixture must resolve")
    };
    let id = proof.operation_id().to_owned();
    drop(coordinator);
    g.fence().await;
    assert!(matches!(
        publication.publish(proof).await,
        Err(PublicationError::StaleOwner)
    ));
    assert!(matches!(
        publication
            .read_json(ReadKind::Record, vec![g.old.clone()], || snapshot(&g))
            .await,
        Err(PublicationError::Unavailable)
    ));
    let storage = StorageInventory::open(g.store.clone(), vec![g.storage(2)], None)
        .await
        .unwrap();
    let recovery = Recovery::open(
        g.store.clone(),
        2,
        vec![g.recovery("A"), g.recovery("B")],
        storage,
        2,
        None,
    )
    .await
    .unwrap();
    let Execution::Resolved(proof) = recovery.recover(&id, &Verifier(&g)).await.unwrap() else {
        panic!("fenced operation must resolve")
    };
    assert_eq!(
        publication.publish(proof).await.unwrap().state,
        OperationState::Completed
    );
    publication
        .read_json(ReadKind::Record, vec![g.old.clone()], || snapshot(&g))
        .await
        .unwrap();
    g.close().await;
}

#[tokio::test]
async fn read_only_file_capabilities_reject_aliases_stale_versions_and_in_place_edits() {
    let g = Generation::create().await;
    let (coordinator, _, _) = setup(&g, None).await;
    let publication = Publication::new(g.store.clone(), limits()).unwrap();
    let settings = |root| FileReadSettings {
        resource: "storage-main".into(),
        root,
        max_file_bytes: 4096,
        max_open_files: 1,
        max_lifetime: Duration::from_secs(30),
        chunk_deadline: Duration::from_secs(2),
    };
    assert!(matches!(
        CommittedFiles::open(g.store.clone(), settings(g.roots.staging.clone())).await,
        Err(PublicationError::Verification)
    ));
    let files = CommittedFiles::open(g.store.clone(), settings(g.roots.native.clone()))
        .await
        .unwrap();
    let original = files.inspect("existing").await.unwrap();
    std::os::unix::fs::symlink("existing", g.roots.native.join("alias")).unwrap();
    for path in ["../existing", "alias"] {
        assert!(matches!(
            publication
                .pin_download(vec![g.old.clone()], &files, || async {
                    Ok(FileSelection {
                        path: path.into(),
                        version: original.clone(),
                    })
                })
                .await,
            Err(PublicationError::Invalid)
        ));
    }
    fs::rename(
        g.roots.native.join("existing"),
        g.roots.native.join("previous"),
    )
    .unwrap();
    fs::write(g.roots.native.join("existing"), b"replacement").unwrap();
    assert!(matches!(
        publication
            .pin_download(vec![g.old.clone()], &files, || async {
                Ok(FileSelection {
                    path: "existing".into(),
                    version: original,
                })
            })
            .await,
        Err(PublicationError::Verification)
    ));
    let current = files.inspect("existing").await.unwrap();
    let mut pinned = publication
        .pin_download(vec![g.old.clone()], &files, || async {
            Ok(FileSelection {
                path: "existing".into(),
                version: current,
            })
        })
        .await
        .unwrap();
    // Deliberate out-of-contract native tampering must terminate the stream.
    fs::write(g.roots.native.join("existing"), b"tampered").unwrap();
    assert!(matches!(
        pinned.read_chunk(0, 64).await,
        Err(PublicationError::Verification)
    ));
    drop(pinned);
    let previous = files.inspect("previous").await.unwrap();
    let mut pinned = publication
        .pin_download(vec![g.old.clone()], &files, || async {
            Ok(FileSelection {
                path: "previous".into(),
                version: previous,
            })
        })
        .await
        .unwrap();
    fs::remove_file(g.roots.native.join("previous")).unwrap();
    assert_eq!(pinned.read_chunk(0, 64).await.unwrap(), b"original");
    drop(pinned);
    let mut expiring = settings(g.roots.native.clone());
    expiring.max_lifetime = Duration::from_millis(100);
    let files = CommittedFiles::open(g.store.clone(), expiring)
        .await
        .unwrap();
    let version = files.inspect("existing").await.unwrap();
    let mut pinned = publication
        .pin_download(vec![g.old.clone()], &files, || async {
            Ok(FileSelection {
                path: "existing".into(),
                version,
            })
        })
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(matches!(
        pinned.read_chunk(0, 64).await,
        Err(PublicationError::Unavailable)
    ));
    drop(coordinator);
    g.fence().await;
    g.close().await;
}
