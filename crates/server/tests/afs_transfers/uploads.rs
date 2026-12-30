use super::*;
use openmis_contracts::{Wire, dto};
use openmis_coordination::{
    operation::{OperationRequest, RequestIdentity},
    transfers::{Error, Owner as TransferOwner, Transfer},
};
use openmis_domain::transfer::Limits;
use openmis_server::services::{
    chunks::{ChunkRequest, ChunkServices, ChunkSettings, VerifiedUpload},
    transfers::{AuthorizedTarget, TransferAccess, TransferServices, TransferSettings},
};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, time::Duration};
// Test-only admission stub; the real mutation still checks native permissions.
pub struct Access {
    actor: String,
    owner: TransferOwner,
}
impl TransferAccess for Access {
    async fn check_visibility(&self, actor: &str, t: &Transfer, _: i64) -> Result<(), Error> {
        if actor == self.actor && t.owner == self.owner {
            Ok(())
        } else {
            Err(Error::NotFound)
        }
    }
    async fn authorize(
        &self,
        actor: &str,
        _: &dto::TransferTarget,
        _: i64,
    ) -> Result<AuthorizedTarget, Error> {
        if actor != self.actor {
            return Err(Error::NotFound);
        }
        Ok(AuthorizedTarget {
            owner: self.owner.clone(),
            resource: "afs-storage".into(),
        })
    }
}
impl setup::Environment {
    pub async fn components(
        &self,
        clock: Arc<dyn Fn() -> i64 + Send + Sync>,
    ) -> (Arc<TransferServices<Access>>, Arc<ChunkServices<Access>>) {
        self.components_with(
            Access {
                actor: self.f.actor.clone(),
                owner: TransferOwner {
                    kind: "objects".into(),
                    id: self.owner.clone(),
                },
            },
            clock,
        )
        .await
    }
    pub async fn components_with<A: TransferAccess>(
        &self,
        access: A,
        clock: Arc<dyn Fn() -> i64 + Send + Sync>,
    ) -> (Arc<TransferServices<A>>, Arc<ChunkServices<A>>) {
        let api = Arc::new(
            TransferServices::new(
                self.f.store.clone(),
                access,
                TransferSettings {
                    limits: Limits {
                        max_files: 16,
                        max_total_bytes: self.storage.max_file_bytes,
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
            api.clone(),
            vec![self.driver.clone()],
            ChunkSettings {
                max_concurrent: 2,
                max_verifications: 1,
                chunk_deadline: Duration::from_secs(10),
                verification_deadline: Duration::from_secs(30),
            },
            clock,
        )
        .await
        .unwrap();
        (api, Arc::new(chunks))
    }
    pub async fn upload(
        &self,
        key: &str,
        target: Value,
        contents: &[(&str, &[u8])],
    ) -> (Transfer, OperationRequest, VerifiedUpload) {
        let (api, chunks) = self.components(Arc::new(|| 1001)).await;
        let files:Vec<_>=contents.iter().enumerate().map(|(i,(path,bytes))|json!({"file_key":format!("file-{i}"),"logical_path":path,"size_bytes":bytes.len().to_string()})).collect();
        let input = dto::CreateTransferRequest::from_json(
            &json!({"target":target,"files":files}).to_string(),
        )
        .unwrap();
        let transfer = api
            .create(&self.f.actor, &format!("afs-upload-{key}"), &input, 1000)
            .await
            .unwrap();
        let mut checksums = BTreeMap::new();
        for (file, (_, bytes)) in transfer.manifest.files().iter().zip(contents) {
            let digest = format!("{:x}", Sha256::digest(bytes));
            checksums.insert(file.file_key.clone(), digest.clone());
            if !bytes.is_empty() {
                chunks
                    .put(
                        &self.f.actor,
                        &transfer.id,
                        &ChunkRequest {
                            manifest_revision: transfer.manifest_revision.clone(),
                            index: file.first_chunk_index,
                            file_key: file.file_key.clone(),
                            file_offset_bytes: 0,
                            size_bytes: bytes.len() as u64,
                            total_file_bytes: bytes.len() as u64,
                            sha256: digest,
                        },
                        *bytes,
                    )
                    .await
                    .unwrap();
            }
        }
        let upload = chunks
            .verify(
                &self.f.actor,
                &transfer.id,
                &transfer.manifest_revision,
                &checksums,
            )
            .await
            .unwrap();
        let request = OperationRequest {
            principal: self.f.actor.clone(),
            idempotency_key: format!("afs-finalize-{key}"),
            identity: RequestIdentity {
                operation_id: "finalize_transfer".into(),
                target: format!("transfer:{}", transfer.id),
                payload: json!({"manifest_revision":transfer.manifest_revision,"file_checksums":checksums.iter().map(|(key,sha)|json!({"file_key":key,"sha256":sha})).collect::<Vec<_>>()}),
                preconditions: BTreeMap::new(),
            },
        };
        (transfer, request, upload)
    }
}
