//! Four-participant publication against fresh real native schema copies. This
//! composes the adapters, not the unfinished public mutable-file service.
#[path = "afs_publication/cross_owner.rs"]
mod cross_owner;
#[path = "afs_publication/fixture.rs"]
mod fixture;
#[path = "model_activation/fixture.rs"]
#[allow(
    dead_code,
    reason = "Shared restored native fixture also has model helpers."
)]
mod model_fixture;
#[path = "afs_publication/mutation.rs"]
mod mutation;
#[path = "afs_publication/reads.rs"]
mod reads;
#[path = "afs_publication/retirement.rs"]
mod retirement;
#[path = "afs_publication/snapshots.rs"]
mod snapshots;
use openmis_compatibility::openbis_7_0::{
    afs::{
        AfsIncoming, AfsOwnerWriter, initial_location,
        operations::{Command, Limits, Place},
    },
    mutations::NativeMutationRules,
    storage::{
        CommittedLocation, DatasetCreatedNotification, ShareBinding, StoreBinding, StoreBindings,
    },
};
use openmis_coordination::{
    afs::OwnerTree,
    coordinator::{
        Coordinator, CoordinatorError, CoordinatorEvent, CoordinatorLimits, CoordinatorObserver,
        CoordinatorPoint, Execution, ResultVerifier, Verification,
    },
    operation::{OperationLimits, OperationRequest, OperationState, Outcome, RequestIdentity},
    participant::PgInventory,
    storage_participant::StorageInventory,
};
use openmis_domain::{
    entities::mutations::RecordClass,
    files::{LogicalPath, Owner},
};
use openmis_server::services::files::{AfsCatalog, AfsCatalogSettings, AuxiliaryParticipant};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    io::Cursor,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

struct Interrupt(AtomicBool);
impl CoordinatorObserver for Interrupt {
    fn reached(&self, event: &CoordinatorEvent<'_>) -> Result<(), CoordinatorError> {
        if event.point == CoordinatorPoint::ParticipantResolved
            && !self.0.swap(true, Ordering::SeqCst)
        {
            Err(CoordinatorError::Interrupted)
        } else {
            Ok(())
        }
    }
}
struct Verify<'a> {
    f: &'a model_fixture::Fixture,
    aux: &'a [fixture::Auxiliary],
    owner: String,
    path: PathBuf,
}
impl ResultVerifier for Verify<'_> {
    async fn verify(&self, v: &Verification<'_>) -> Result<(), CoordinatorError> {
        let committed = v.outcome == Outcome::Commit;
        let main:Option<(bool,String,String)>=sqlx::query_as("SELECT d.afs_data,d.pers_id_registerer::text,s.perm_id FROM data_all d JOIN samples_all s ON s.id=d.samp_id WHERE d.code=$1").bind(&self.owner).fetch_optional(&self.f.native).await.map_err(|_|CoordinatorError::Unavailable)?;
        if if committed {
            main != Some((true, self.f.actor.clone(), self.owner.clone()))
        } else {
            main.is_some()
        } {
            return Err(CoordinatorError::Verification);
        }
        let id = v
            .operation
            .allocated_ids
            .iter()
            .find_map(|s| s.strip_prefix("native-message:"))
            .and_then(|s| s.parse().ok())
            .ok_or(CoordinatorError::Verification)?;
        let process = v
            .operation
            .allocated_ids
            .iter()
            .find_map(|s| s.strip_prefix("native-message-process:"))
            .ok_or(CoordinatorError::Verification)?;
        let mut messages = self.aux[0]
            .pool
            .acquire()
            .await
            .map_err(|_| CoordinatorError::Unavailable)?;
        if !DatasetCreatedNotification::verify_in(
            &mut messages,
            &self.aux[0].identity,
            id,
            process,
            &self.owner,
            committed,
        )
        .await
        .map_err(|_| CoordinatorError::Verification)?
        {
            return Err(CoordinatorError::Verification);
        }
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM data_sets WHERE code=$1")
            .bind(&self.owner)
            .fetch_one(&self.aux[1].pool)
            .await
            .map_err(|_| CoordinatorError::Unavailable)?;
        if count != 0 {
            return Err(CoordinatorError::Verification);
        }
        if committed {
            if fs::read(&self.path).map_err(|_| CoordinatorError::Verification)?
                != b"coordinated native content"
            {
                return Err(CoordinatorError::Verification);
            }
        } else if self.path.exists() {
            return Err(CoordinatorError::Verification);
        }
        Ok(())
    }
}
#[tokio::test]
async fn native_afs_registration_message_and_initial_bytes_commit_abort_and_recover_together() {
    for (expire, interrupt, reject) in [
        (false, false, None),
        (true, false, None),
        (false, true, None),
        (false, false, Some("location")),
        (false, false, Some("pathinfo")),
        (false, false, Some("indexed_owner")),
    ] {
        let f = model_fixture::fixture().await;
        let mut aux = fixture::auxiliary().await;
        let settings = fixture::storage(&f).await;
        let storage = StorageInventory::open(f.store.clone(), vec![settings.clone()], None)
            .await
            .unwrap();
        let driver = storage.get("afs-storage").unwrap();
        let owner:String=sqlx::query_scalar("SELECT s.perm_id FROM samples_all s JOIN sample_types t ON t.id=s.saty_id WHERE s.space_id IS NOT NULL AND s.expe_id IS NULL AND s.del_id IS NULL AND NOT s.frozen AND NOT t.is_managed_internally AND s.immutable_data_timestamp IS NULL AND NOT EXISTS(SELECT 1 FROM data_all d WHERE d.code=s.perm_id) ORDER BY s.id LIMIT 1").fetch_one(&f.native).await.unwrap();
        let uuid: String = sqlx::query_scalar("SELECT uuid FROM data_stores WHERE code='AFS'")
            .fetch_one(&f.native)
            .await
            .unwrap();
        if reject == Some("indexed_owner") {
            sqlx::query("INSERT INTO data_sets(id,code,location) VALUES(nextval('data_sets_id_seq'),$1,'unexpected-afs-index')")
                .bind(&owner).execute(&aux[1].pool).await.unwrap();
        }
        let location = CommittedLocation {
            resource: "afs-storage".into(),
            relative_directory: format!("share ü/{}", initial_location(&uuid, &owner).unwrap()),
        };
        let bindings = StoreBindings::new(vec![StoreBinding {
            code: "AFS".into(),
            uuid: uuid.clone(),
            shares: vec![ShareBinding {
                id: "1".into(),
                resource: "afs-storage".into(),
                relative_prefix: "share ü".into(),
            }],
        }])
        .unwrap();
        let reader = Arc::new(reads::services(&f, bindings.clone(), &settings).await);
        let read_owner = Owner {
            kind: RecordClass::Object,
            id: owner.clone(),
        };
        let empty_read = reader
            .observe(&f.actor, chrono::Utc::now().timestamp(), &read_owner)
            .await
            .unwrap();
        assert!(empty_read.owner.location.is_none());
        assert!(empty_read.tree.is_none());
        let writer = AfsOwnerWriter::new(
            f.access.clone(),
            bindings,
            AfsIncoming {
                store_code: "AFS".into(),
                store_uuid: uuid,
                share: "1".into(),
            },
        )
        .unwrap()
        .with_native_rules(NativeMutationRules::from_native_settings(
            Some(true),
            Some(".*"),
        ));
        let mut pathinfo_identity = aux[1].identity.clone();
        if reject == Some("pathinfo") {
            pathinfo_identity.database.push_str("_different");
        }
        let mut work_location = location.clone();
        if reject == Some("location") {
            work_location.relative_directory.push_str("/different");
        }
        let catalog = Arc::new(
            AfsCatalog::new(
                AfsCatalogSettings {
                    main_resource: "model-native".into(),
                    messages: AuxiliaryParticipant {
                        resource: "afs-messages".into(),
                        identity: aux[0].identity.clone(),
                    },
                    pathinfo: AuxiliaryParticipant {
                        resource: "afs-pathinfo".into(),
                        identity: pathinfo_identity,
                    },
                },
                writer,
                f.access.clone(),
            )
            .unwrap(),
        );
        let stager = openmis_server::services::files::AfsStager::new(
            reader.clone(),
            catalog.clone(),
            f.access.clone(),
            vec![driver.clone()],
            openmis_server::services::files::AfsStagingSettings {
                plan: Limits {
                    max_entries: 64,
                    max_steps: 32,
                },
                max_inventory_bytes: 65536,
                max_concurrent: 2,
            },
        )
        .unwrap();
        let command = || Command::CreateDirectory {
            target: Place {
                owner: owner.clone(),
                path: LogicalPath::parse("/folder").unwrap(),
            },
        };
        let owners = || BTreeMap::from([(owner.clone(), read_owner.clone())]);
        assert!(
            stager
                .stage(
                    &f.observer,
                    chrono::Utc::now().timestamp(),
                    owners(),
                    command(),
                    |_| unreachable!(),
                    None
                )
                .await
                .is_err()
        );
        let orphan = settings.committed_root.join(&location.relative_directory);
        fs::create_dir_all(&orphan).unwrap();
        fs::write(
            orphan.join("unknown-native-bytes"),
            b"orphaned fixture bytes",
        )
        .unwrap();
        assert!(matches!(
            stager
                .stage(
                    &f.actor,
                    chrono::Utc::now().timestamp(),
                    owners(),
                    command(),
                    |_| unreachable!(),
                    None
                )
                .await,
            Err(CoordinatorError::Precondition)
        ));
        fs::rename(
            &orphan,
            settings
                .committed_root
                .parent()
                .unwrap()
                .join("unregistered-byte-fixture"),
        )
        .unwrap();
        let content = driver
            .stage(Cursor::new(b"coordinated native content"))
            .await
            .unwrap();
        let staged = stager
            .stage_uploads(
                &f.actor,
                chrono::Utc::now().timestamp(),
                read_owner.clone(),
                BTreeMap::from([(LogicalPath::parse("/folder/file").unwrap(), content)]),
                |_| unreachable!(),
            )
            .await
            .unwrap();
        assert_eq!(staged.resource, location.resource);
        assert_eq!(staged.owners.len(), 1);
        assert_eq!(staged.owners[0].location, location);
        assert_eq!(
            staged.observations[&owner].native_revision,
            empty_read.owner.revision
        );
        assert_eq!(
            staged.observations[&owner].files_revision,
            empty_read.revision
        );
        let plan = staged.publication;
        let driver = driver.clone();
        let work = mutation::Work {
            catalog: catalog.clone(),
            actor: f.actor.clone(),
            owner: Owner {
                kind: RecordClass::Object,
                id: owner.clone(),
            },
            location: work_location,
            sources: Vec::new(),
            storage: Some(plan),
            plan: None,
            expire,
            extension: None,
        };
        let mut databases = vec![f.native_participant()];
        databases.extend(aux.iter_mut().map(|a| a.settings.take().unwrap()));
        let observer: Option<Arc<dyn CoordinatorObserver>> = interrupt
            .then(|| Arc::new(Interrupt(AtomicBool::new(false))) as Arc<dyn CoordinatorObserver>);
        let coordinator = Coordinator::open(
            f.store.clone(),
            1,
            PgInventory::connect(databases).await.unwrap(),
            storage,
            CoordinatorLimits {
                operations: OperationLimits {
                    max_pending: 64,
                    max_request_bytes: 65536,
                    max_targets: 64,
                },
                max_active: 2,
                max_result_bytes: 65536,
            },
            observer,
        )
        .await
        .unwrap();
        let verifier = Verify {
            f: &f,
            aux: &aux,
            owner: owner.clone(),
            path: settings
                .committed_root
                .join(&location.relative_directory)
                .join("folder/file"),
        };
        let request = OperationRequest {
            principal: f.actor.clone(),
            idempotency_key: "initial-afs-native-publication".into(),
            identity: RequestIdentity {
                operation_id: "commit_transfer".into(),
                target: owner.clone(),
                payload: json!({"fixture_initial_file":true}),
                preconditions: BTreeMap::new(),
            },
        };
        let result = coordinator.execute(request.clone(), work, &verifier).await;
        if let Some(reason) = reject {
            assert!(matches!(
                (&result, reason),
                (Err(CoordinatorError::Precondition), "location")
                    | (Err(CoordinatorError::Invalid), "pathinfo")
                    | (Err(CoordinatorError::Verification), "indexed_owner")
            ));
            assert!(
                f.store
                    .lookup_operation_request(&request)
                    .await
                    .unwrap()
                    .is_none()
            );
            assert!(
                !settings
                    .committed_root
                    .join(&location.relative_directory)
                    .exists()
            );
            assert_eq!(
                sqlx::query_scalar::<_, i64>("SELECT count(*) FROM data_all WHERE code=$1")
                    .bind(&owner)
                    .fetch_one(&f.native)
                    .await
                    .unwrap(),
                0
            );
            for a in aux {
                a.pool.close().await;
            }
            f.close().await;
            continue;
        }
        let proof = match result.unwrap() {
            Execution::Resolved(proof) => {
                assert!(!interrupt);
                proof
            }
            Execution::Pending { operation_id, .. } => {
                assert!(interrupt);
                assert_ne!(
                    f.store
                        .operation_for(&f.actor, &operation_id)
                        .await
                        .unwrap()
                        .unwrap()
                        .state,
                    OperationState::Completed
                );
                let Execution::Resolved(proof) = coordinator
                    .resume_decided(&operation_id, &verifier)
                    .await
                    .unwrap()
                else {
                    panic!("recovery must resolve")
                };
                proof
            }
            Execution::Replay(_) => panic!("fresh request cannot replay"),
        };
        use openmis_coordination::publication::{PublicationError, ReadKind};
        let storage_scope =
            openmis_compatibility::openbis_7_0::storage::storage_resource("afs-storage");
        assert!(matches!(
            f.publication
                .read_json(ReadKind::Record, vec![storage_scope.clone()], || async {
                    Ok(json!({"fixture":true}))
                })
                .await,
            Err(PublicationError::Unavailable)
        ));
        assert!(matches!(
            reader
                .observe(&f.actor, chrono::Utc::now().timestamp(), &read_owner)
                .await,
            Err(openmis_compatibility::openbis_7_0::storage::StorageError::Unavailable)
        ));
        let receipt = f.publication.publish(proof).await.unwrap();
        let observed = reader
            .observe(&f.actor, chrono::Utc::now().timestamp(), &read_owner)
            .await;
        if expire {
            // The fixture expires the actor in the same aborted transaction;
            // rollback restores both authorization and the empty native owner.
            let observed = observed.unwrap();
            assert!(observed.owner.location.is_none());
            assert!(observed.tree.is_none());
        } else {
            let observed = observed.unwrap();
            assert_eq!(observed.owner.location.as_ref(), Some(&location));
            assert!(
                observed
                    .tree
                    .as_ref()
                    .unwrap()
                    .entries()
                    .contains_key(&format!("{}/folder/file", location.relative_directory))
            );
            assert_ne!(observed.revision, empty_read.revision);
            assert_eq!(
                observed.revision,
                reader
                    .observe(&f.actor, chrono::Utc::now().timestamp(), &read_owner)
                    .await
                    .unwrap()
                    .revision
            );
        }
        f.publication
            .read_json(ReadKind::Record, vec![storage_scope], || async {
                Ok(json!({"fixture":true}))
            })
            .await
            .unwrap();
        let Execution::Replay(replay) = coordinator
            .execute(request, ReplayOnly, &verifier)
            .await
            .unwrap()
        else {
            panic!("completed identity must replay")
        };
        assert_eq!(replay.id, receipt.id);
        assert_eq!(
            receipt.state,
            if expire {
                OperationState::Failed
            } else {
                OperationState::Completed
            }
        );
        let participants = f.store.participants(&receipt.id, 1).await.unwrap();
        assert_eq!(participants.len(), 4);
        assert!(participants.iter().all(|p| p.state()
            == if expire {
                openmis_coordination::participant::ParticipantState::Aborted
            } else {
                openmis_coordination::participant::ParticipantState::Committed
            }));
        if expire {
            assert!(
                !settings
                    .committed_root
                    .join(&location.relative_directory)
                    .exists()
            );
        }
        if !expire && !interrupt {
            reads::identities(&f, &reader, &settings, &read_owner).await;
            snapshots::run(
                &f,
                &aux,
                &coordinator,
                &driver,
                snapshots::Services {
                    catalog: catalog.clone(),
                    reads: reader.clone(),
                },
                &owner,
                &location,
            )
            .await;
            reads::snapshot_integrity(&f, &reader, &settings, &read_owner).await;
            let snapshot_reads = openmis_server::services::snapshots::SnapshotServices::new(
                f.store.clone(),
                reader.clone(),
                2,
                std::time::Duration::from_secs(10),
            )
            .unwrap();
            let list = snapshot_reads
                .list(
                    &f.actor,
                    chrono::Utc::now().timestamp(),
                    &read_owner,
                    openmis_server::services::records::PageRequest {
                        limit: 1,
                        cursor: None,
                    },
                )
                .await
                .unwrap();
            let openmis_contracts::values::Nullable::Value(snapshot_cursor) =
                list.value.page.next_cursor
            else {
                panic!("two groups")
            };
            let retained = f
                .store
                .file_snapshot("captured-group-false")
                .await
                .unwrap()
                .unwrap();
            retirement::run(
                &f,
                &aux,
                &coordinator,
                &driver,
                catalog.clone(),
                &owner,
                &location,
            )
            .await;
            assert!(matches!(
                snapshot_reads
                    .list(
                        &f.actor,
                        chrono::Utc::now().timestamp(),
                        &read_owner,
                        openmis_server::services::records::PageRequest {
                            limit: 1,
                            cursor: Some(snapshot_cursor)
                        }
                    )
                    .await,
                Err(openmis_compatibility::openbis_7_0::storage::StorageError::StaleCursor)
            ));
            drop(snapshot_reads);
            let version = &retained.manifest.entries[0];
            let mut download = reader
                .download_version(
                    &f.actor,
                    chrono::Utc::now().timestamp(),
                    &version.file_id,
                    Some(&version.version),
                )
                .await
                .unwrap();
            assert_eq!(
                download.pinned.read_chunk(0, 65536).await.unwrap(),
                b"coordinated native content"
            );
            drop(download);
            cross_owner::run(&f, &aux, &coordinator, &driver, catalog, &owner, &stager).await;
            let mut relocated = reader
                .download_version(
                    &f.actor,
                    chrono::Utc::now().timestamp(),
                    &version.file_id,
                    Some(&version.version),
                )
                .await
                .unwrap();
            assert_eq!(
                relocated.pinned.read_chunk(0, 65536).await.unwrap(),
                b"coordinated native content"
            );
            drop(relocated);
            reads::missing_root(&f, &reader, &settings, &read_owner, &location).await;
        }
        for a in aux {
            a.pool.close().await;
        }
        f.close().await;
    }
}

struct ReplayOnly;
impl openmis_coordination::coordinator::Mutation for ReplayOnly {
    fn databases(&self) -> Vec<String> {
        panic!("replay must not reopen native participants")
    }
    async fn validate(
        &mut self,
        _: &mut openmis_coordination::coordinator::Validation,
    ) -> Result<openmis_coordination::coordinator::MutationPlan, CoordinatorError> {
        panic!("replay must not validate again")
    }
    async fn apply(
        &mut self,
        _: &mut openmis_coordination::coordinator::WriteSet,
    ) -> Result<openmis_coordination::coordinator::CommitResult, CoordinatorError> {
        panic!("replay must not apply again")
    }
    async fn before_prepare(
        &mut self,
        _: &mut openmis_coordination::coordinator::WriteSet,
    ) -> Result<(), CoordinatorError> {
        panic!("replay must not prepare again")
    }
}
