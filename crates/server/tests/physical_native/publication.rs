//! Full physical upload composition in isolated native copies and filesystem roots.
use super::*;
use openmis_compatibility::openbis_7_0::storage::{ShareBinding, StoreBinding, StoreBindings};
use openmis_contracts::{Wire, dto};
use openmis_coordination::{
    coordinator::{
        CommitResult, Coordinator, CoordinatorError, CoordinatorEvent, CoordinatorLimits,
        CoordinatorObserver, CoordinatorPoint, Execution, Mutation, MutationPlan, Validation,
        WriteSet,
    },
    operation::{OperationLimits, OperationRequest, OperationState, RequestIdentity},
    participant::PgInventory,
    storage_participant::StorageInventory,
    transfers::{Error, Owner},
};
use openmis_domain::transfer::{Limits, State};
use openmis_server::services::{
    chunks::{ChunkRequest, ChunkServices, ChunkSettings},
    native::{MessagesSettings, NativeServices, NativeSettings},
    transfer_publication::{
        DatasetTransferMutation, DatasetTransferServices, DatasetTransferSettings, PathinfoSettings,
    },
    transfers::{AuthorizedTarget, TransferAccess, TransferServices, TransferSettings},
};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
struct Access {
    actor: String,
    owner: Owner,
}
impl TransferAccess for Access {
    async fn check_visibility(
        &self,
        actor: &str,
        transfer: &openmis_coordination::transfers::Transfer,
        _: i64,
    ) -> Result<(), Error> {
        if actor == self.actor && transfer.owner == self.owner {
            Ok(())
        } else {
            Err(Error::NotFound)
        }
    }

    async fn authorize(
        &self,
        actor: &str,
        target: &dto::TransferTarget,
        _: i64,
    ) -> Result<AuthorizedTarget, Error> {
        let dto::TransferTarget::DatasetRegistration { owner, .. } = target else {
            return Err(Error::Invalid);
        };
        if actor != self.actor || owner.id.0 != self.owner.id {
            return Err(Error::NotFound);
        }
        Ok(AuthorizedTarget {
            owner: self.owner.clone(),
            resource: "afs-storage".into(),
        })
    }
}
struct Stop(AtomicBool);
impl CoordinatorObserver for Stop {
    fn reached(&self, event: &CoordinatorEvent<'_>) -> Result<(), CoordinatorError> {
        if event.point == CoordinatorPoint::DecisionCommitted
            && self.0.swap(false, Ordering::SeqCst)
        {
            Err(CoordinatorError::Interrupted)
        } else {
            Ok(())
        }
    }
}
struct Work {
    inner: DatasetTransferMutation,
    abort: bool,
}
impl Mutation for Work {
    fn databases(&self) -> Vec<String> {
        self.inner.databases()
    }
    fn receipt_authorization(&self) -> Option<Value> {
        self.inner.receipt_authorization()
    }
    async fn validate(&mut self, v: &mut Validation) -> Result<MutationPlan, CoordinatorError> {
        self.inner.validate(v).await
    }
    async fn apply(&mut self, w: &mut WriteSet) -> Result<CommitResult, CoordinatorError> {
        self.inner.apply(w).await
    }
    async fn before_prepare(&mut self, w: &mut WriteSet) -> Result<(), CoordinatorError> {
        self.inner.before_prepare(w).await?;
        if self.abort {
            Err(CoordinatorError::Precondition)
        } else {
            Ok(())
        }
    }
}
#[tokio::test]
async fn verified_chunks_main_pathinfo_messages_and_tree_publish_and_recover_together() {
    for (abort, interrupt, guided, missing) in [
        (false, false, false, false),
        (true, false, false, false),
        (false, true, false, false),
        (false, false, true, false),
        (false, false, true, true),
        (false, true, true, false),
    ] {
        let f = fixture::fixture().await;
        let mut aux = auxiliary_fixture::auxiliary().await;
        let storage_settings = auxiliary_fixture::storage(&f).await;
        let inventory =
            StorageInventory::open(f.store.clone(), vec![storage_settings.clone()], None)
                .await
                .unwrap();
        let driver = inventory.get("afs-storage").unwrap().clone();
        let command = command(&f, false).await;
        let CreationKind::PhysicalDataset {
            owner: DatasetOwner::Collection(owner),
            datastore,
            storage: physical,
        } = command.kind
        else {
            panic!("fixture collection")
        };
        let dataset_count: i64 = sqlx::query_scalar("SELECT count(*) FROM data_all")
            .fetch_one(&f.native)
            .await
            .unwrap();
        let guidance = if guided {
            Some(super::guidance::setup(&f, &owner).await)
        } else {
            None
        };
        let native = NativeServices::new(
            f.native.clone(),
            f.access.clone(),
            f.publication.clone(),
            NativeSettings {
                main_resource: "model-native".into(),
                messages: Some(MessagesSettings {
                    resource: aux[0].settings.as_ref().unwrap().resource.clone(),
                    identity: aux[0].identity.clone(),
                    pool: aux[0].pool.clone(),
                }),
                default_datastore: Some(datastore.clone()),
                rules: NativeMutationRules::from_native_settings(Some(true), Some(".*")),
                reads: ReadSettings {
                    max_page_size: 100,
                    max_scan: 4096,
                    max_native_bytes: 8_388_608,
                    deadline: Duration::from_secs(10),
                },
            },
        )
        .unwrap();
        let native = if let Some((guidance, _)) = &guidance {
            native.with_process_guidance(guidance.clone())
        } else {
            native
        };
        let publisher = DatasetTransferServices::new(
            f.store.clone(),
            native,
            DatasetTransferSettings {
                pathinfo: PathinfoSettings {
                    resource: aux[1].settings.as_ref().unwrap().resource.clone(),
                    identity: aux[1].identity.clone(),
                    pool: aux[1].pool.clone(),
                },
                bindings: StoreBindings::new(vec![StoreBinding {
                    code: datastore.clone(),
                    uuid: physical.store_uuid.clone(),
                    shares: vec![ShareBinding {
                        id: "1".into(),
                        resource: "afs-storage".into(),
                        relative_prefix: "share ü".into(),
                    }],
                }])
                .unwrap(),
                datastore,
                store_uuid: physical.store_uuid,
                share: "1".into(),
                max_tree_entries: 64,
                max_tree_bytes: 65536,
                max_concurrent_staging: 2,
                staging_deadline: Duration::from_secs(30),
            },
            driver.clone(),
            Arc::new(|| 1002),
        )
        .await
        .unwrap();
        let transfer_api = Arc::new(
            TransferServices::new(
                f.store.clone(),
                Access {
                    actor: f.actor.clone(),
                    owner: Owner {
                        kind: "collections".into(),
                        id: owner.clone(),
                    },
                },
                TransferSettings {
                    limits: Limits {
                        max_files: 16,
                        max_total_bytes: 1048576,
                        max_manifest_bytes: 65536,
                    },
                    lifetime_seconds: 100,
                    max_pending: 16,
                    max_concurrent: 2,
                    deadline: Duration::from_secs(10),
                    epoch: 1,
                },
            )
            .unwrap(),
        );
        let chunks = ChunkServices::new(
            transfer_api.clone(),
            vec![driver],
            ChunkSettings {
                max_concurrent: 2,
                max_verifications: 1,
                chunk_deadline: Duration::from_secs(10),
                verification_deadline: Duration::from_secs(30),
            },
            Arc::new(|| 1001),
        )
        .await
        .unwrap();
        let contents: [(&str, &[u8]); 4] = [
            ("root.bin", b"OpenMIS private physical upload\0\xff\n"),
            ("nested ü/empty.bin", b""),
            ("nested ü/value.bin", b"nested\0bytes\xff"),
            ("sample:1/measurement", b"colon path\n"),
        ];
        let files:Vec<_>=contents.iter().enumerate().map(|(i,(path,bytes))|json!({"file_key":format!("file-{i}"),"logical_path":path,"size_bytes":bytes.len().to_string()})).collect();
        let mut target = json!({"kind":"dataset_registration","owner":{"kind":"collections","id":owner},"type_code":command.type_code,"properties":{}});
        if let Some((_, context)) = &guidance {
            target["type_code"] = json!("QUALITY_SPECIMEN");
            target["process_context"] = context.clone();
            if !missing {
                target["properties"] = json!({"QUALITY_SCORE":{"kind":"integer","value":"7"}});
            }
        }
        let input = dto::CreateTransferRequest::from_json(
            &json!({"target":target,"files":files}).to_string(),
        )
        .unwrap();
        let t = transfer_api
            .create(&f.actor, "physical-upload-0001", &input, 1000)
            .await
            .unwrap();
        let mut checksums = BTreeMap::new();
        for (file, (_, bytes)) in t.manifest.files().iter().zip(contents) {
            let digest = format!("{:x}", Sha256::digest(bytes));
            checksums.insert(file.file_key.clone(), digest.clone());
            if !bytes.is_empty() {
                chunks
                    .put(
                        &f.actor,
                        &t.id,
                        &ChunkRequest {
                            manifest_revision: t.manifest_revision.clone(),
                            index: file.first_chunk_index,
                            file_key: file.file_key.clone(),
                            file_offset_bytes: 0,
                            size_bytes: bytes.len() as u64,
                            total_file_bytes: bytes.len() as u64,
                            sha256: digest,
                        },
                        bytes,
                    )
                    .await
                    .unwrap();
            }
        }
        let upload = chunks
            .verify(&f.actor, &t.id, &t.manifest_revision, &checksums)
            .await
            .unwrap();
        let request = OperationRequest {
            principal: f.actor.clone(),
            idempotency_key: "physical-finalize-0001".into(),
            identity: RequestIdentity {
                operation_id: "finalize_transfer".into(),
                target: format!("transfer:{}", t.id),
                payload: json!({"manifest_revision":t.manifest_revision,"file_checksums":checksums.iter().map(|(key,sha)|json!({"file_key":key,"sha256":sha})).collect::<Vec<_>>()}),
                preconditions: BTreeMap::new(),
            },
        };
        let work = publisher.prepare(request.clone(), upload).await.unwrap();
        let mut databases = vec![f.native_participant()];
        databases.extend(aux.iter_mut().map(|a| a.settings.take().unwrap()));
        let observer: Option<Arc<dyn CoordinatorObserver>> = interrupt
            .then(|| Arc::new(Stop(AtomicBool::new(true))) as Arc<dyn CoordinatorObserver>);
        let coordinator = Coordinator::open(
            f.store.clone(),
            1,
            PgInventory::connect(databases).await.unwrap(),
            inventory,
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
        let execution = coordinator
            .execute(request, Work { inner: work, abort }, &publisher)
            .await
            .unwrap();
        let proof = match execution {
            Execution::Resolved(proof) => proof,
            Execution::Pending {
                operation_id,
                error,
            } if interrupt => {
                assert_eq!(error, CoordinatorError::Interrupted);
                assert_eq!(
                    f.store
                        .transfer_published_resources(&f.actor, &t.id)
                        .await
                        .unwrap(),
                    None
                );
                let resumed = coordinator
                    .resume_decided(&operation_id, &publisher)
                    .await
                    .unwrap();
                let Execution::Resolved(proof) = resumed else {
                    panic!("decided upload must recover")
                };
                proof
            }
            Execution::Pending { error, .. } => panic!("unexpected pending upload: {error:?}"),
            other => panic!(
                "unexpected execution pending={}",
                matches!(other, Execution::Pending { .. })
            ),
        };
        assert_eq!(
            f.store.transfer(&f.actor, &t.id).await.unwrap().state,
            State::Publishing
        );
        assert_eq!(
            f.store
                .transfer_published_resources(&f.actor, &t.id)
                .await
                .unwrap(),
            None
        );
        let proof = if !abort && !interrupt && !guided {
            super::verification::inconsistent_rows(&f, &aux, &coordinator, &publisher, proof).await
        } else {
            proof
        };
        let receipt = f.publication.publish(proof).await.unwrap();
        assert_eq!(
            receipt.state,
            if abort || missing {
                OperationState::Failed
            } else {
                OperationState::Completed
            }
        );
        let submissions:Vec<(String,String,String)>=sqlx::query_as("SELECT entity_id,entity_revision,process_revision FROM openmis_control.process_submission WHERE operation_id=$1").bind(&receipt.id).fetch_all(&f.admin).await.unwrap();
        let retained = f
            .store
            .transfer_publication_intent(&receipt.id)
            .await
            .unwrap();
        if missing {
            assert_eq!(receipt.error_code.as_deref(), Some("validation_failed"));
            assert!(retained.is_none());
            assert!(submissions.is_empty());
            let count: i64 = sqlx::query_scalar("SELECT count(*) FROM data_all")
                .fetch_one(&f.native)
                .await
                .unwrap();
            assert_eq!(count, dataset_count);
            let fields:Value=sqlx::query_scalar("SELECT fields FROM openmis_control.operation_validation_error WHERE operation_id=$1").bind(&receipt.id).fetch_one(&f.admin).await.unwrap();
            assert_eq!(fields[0]["path"], "/properties/QUALITY_SCORE");
            drop(coordinator);
            drop(chunks);
            drop(transfer_api);
            drop(publisher);
            for a in aux {
                a.pool.close().await;
            }
            f.close().await;
            continue;
        }
        let retained = retained.unwrap();
        if let Some((_, context)) = &guidance {
            assert_eq!(
                submissions,
                vec![(
                    retained.verification["entity"]["id"]
                        .as_str()
                        .unwrap()
                        .into(),
                    retained.verification["entity"]["revision"]
                        .as_str()
                        .unwrap()
                        .into(),
                    context["process_revision"].as_str().unwrap().into()
                )]
            );
        } else {
            assert!(submissions.is_empty());
        }
        let code = retained.verification["entity"]["code"].as_str().unwrap();
        let path = storage_settings
            .committed_root
            .join("share ü")
            .join(retained.verification["location"].as_str().unwrap());
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM data_all WHERE code=$1")
            .bind(code)
            .fetch_one(&f.native)
            .await
            .unwrap();
        assert_eq!(count, if abort { 0 } else { 1 });
        if abort {
            assert!(!path.exists());
        } else {
            for (relative, bytes) in contents {
                assert_eq!(
                    fs::read(path.join("original/payload").join(relative)).unwrap(),
                    bytes
                );
            }
            let indexed:i64=sqlx::query_scalar("SELECT count(*) FROM data_set_files f JOIN data_sets d ON d.id=f.dase_id WHERE d.code=$1").bind(code).fetch_one(&aux[1].pool).await.unwrap();
            assert_eq!(indexed, 9);
            let resources = f
                .store
                .transfer_published_resources(&f.actor, &t.id)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(resources, retained.resources);
        }
        drop(coordinator);
        drop(chunks);
        drop(transfer_api);
        drop(publisher);
        for a in aux {
            a.pool.close().await;
        }
        f.close().await;
    }
}
