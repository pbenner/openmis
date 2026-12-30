use super::isolated;
use openmis_contracts::{Wire, dto};
use openmis_coordination::{
    control::ControlStore,
    storage_participant::{StorageParticipant, StorageSettings},
    transfers::{Error, Owner, Transfer},
};
use openmis_domain::transfer::Limits;
use openmis_server::services::{
    chunks::{ChunkRequest, ChunkServices, ChunkSettings},
    transfers::{AuthorizedTarget, TransferAccess, TransferServices, TransferSettings},
};
use serde_json::json;
use std::{
    collections::BTreeMap,
    fs,
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::PathBuf,
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering},
    },
    task::{Context, Poll},
    time::Duration,
};
use tokio::io::{AsyncRead, ReadBuf};
pub struct Access(Arc<AtomicBool>, Arc<AtomicBool>);
impl TransferAccess for Access {
    async fn check_visibility(&self, _: &str, _: &Transfer, _: i64) -> Result<(), Error> {
        if self.0.load(Ordering::SeqCst) {
            Ok(())
        } else {
            Err(Error::NotFound)
        }
    }

    async fn authorize(
        &self,
        _: &str,
        _: &dto::TransferTarget,
        _: i64,
    ) -> Result<AuthorizedTarget, Error> {
        if !self.0.load(Ordering::SeqCst) || !self.1.load(Ordering::SeqCst) {
            return Err(Error::NotFound);
        }
        Ok(AuthorizedTarget {
            owner: Owner {
                kind: "objects".into(),
                id: "owner".into(),
            },
            resource: "storage-main".into(),
        })
    }
}
pub struct Fixture {
    pub store: ControlStore,
    pub participant: StorageParticipant,
    pub access: Arc<AtomicBool>,
    pub writable: Arc<AtomicBool>,
    pub transfers: Arc<TransferServices<Access>>,
    pub chunks: ChunkServices<Access>,
    pub now: Arc<AtomicI64>,
    pub buffer: Arc<AtomicUsize>,
    pub staging: PathBuf,
    pub native: PathBuf,
}
pub async fn fixture() -> Fixture {
    fixture_with_deadline(Duration::from_secs(10)).await
}
pub async fn fixture_with_deadline(deadline: Duration) -> Fixture {
    let f = isolated::create().await;
    let base = PathBuf::from(
        std::env::var_os("OPENMIS_STORAGE_TEST_ROOT")
            .expect("Explicit isolated storage root required"),
    );
    assert!(base.is_absolute());
    let base = base.join(&f.installation);
    fs::create_dir_all(&base).unwrap();
    for name in ["native", "state", "staging"] {
        let path = base.join(name);
        fs::create_dir(&path).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let metadata = fs::metadata(&base).unwrap();
    let participant = StorageParticipant::open(
        f.store.clone(),
        StorageSettings {
            resource: "storage-main".into(),
            installation: f.installation,
            epoch: 1,
            committed_root: base.join("native"),
            state_root: base.join("state"),
            staging_root: base.join("staging"),
            max_file_bytes: 16 * 1024 * 1024,
            max_changes: 32,
            max_concurrency: 4,
            owner_uid: metadata.uid(),
            owner_gid: metadata.gid(),
            new_file_mode: 0o640,
            new_directory_mode: 0o750,
        },
        None,
    )
    .await
    .unwrap();
    let access = Arc::new(AtomicBool::new(true));
    let writable = Arc::new(AtomicBool::new(true));
    let transfers = Arc::new(
        TransferServices::new(
            f.store.clone(),
            Access(access.clone(), writable.clone()),
            TransferSettings {
                limits: Limits {
                    max_files: 10,
                    max_total_bytes: 16 * 1024 * 1024,
                    max_manifest_bytes: 65536,
                },
                lifetime_seconds: 100,
                max_pending: 20,
                max_concurrent: 4,
                deadline: Duration::from_secs(10),
                epoch: 1,
            },
        )
        .unwrap(),
    );
    let now = Arc::new(AtomicI64::new(1000));
    let clock = now.clone();
    let chunks = ChunkServices::new(
        transfers.clone(),
        vec![participant.clone()],
        ChunkSettings {
            max_concurrent: 4,
            max_verifications: 2,
            chunk_deadline: deadline,
            verification_deadline: Duration::from_secs(30),
        },
        Arc::new(move || clock.load(Ordering::SeqCst)),
    )
    .await
    .unwrap();
    Fixture {
        store: f.store,
        participant,
        access,
        writable,
        transfers,
        chunks,
        now,
        buffer: Arc::new(AtomicUsize::new(0)),
        staging: base.join("staging"),
        native: base.join("native"),
    }
}
impl Fixture {
    pub async fn create(&self) -> Transfer {
        let request=dto::CreateTransferRequest::from_json(&json!({"target":{"kind":"entity_files","owner":{"kind":"objects","id":"owner"},"parent_id":null},"files":[{"file_key":"empty","logical_path":"Größe/測定.txt","size_bytes":"0"},{"file_key":"data","logical_path":"data","size_bytes":"8388625"}]}).to_string()).unwrap();
        self.transfers
            .create("alice", "chunk-stream-request", &request, 1000)
            .await
            .unwrap()
    }
    pub async fn settle(&self) {
        for _ in 0..100 {
            if fs::read_dir(&self.staging).unwrap().count() == 0 {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}
pub fn header(t: &Transfer, index: u64) -> ChunkRequest {
    let c = t.manifest.chunk(index).unwrap();
    ChunkRequest {
        manifest_revision: t.manifest_revision.clone(),
        index,
        file_key: c.file_key,
        file_offset_bytes: c.file_offset_bytes,
        size_bytes: c.size_bytes,
        total_file_bytes: 8_388_625,
        sha256: if index == 0 {
            "bdf23837181f5808331800c1ae2b4f7d7a839536b10d58491471c50dde23833a"
        } else {
            "77c02360371a4cbab5a30ab913eeaae0d3f1cc1541d3439325153c954f054cb1"
        }
        .into(),
    }
}
pub fn checksums() -> BTreeMap<String, String> {
    BTreeMap::from([
        (
            "empty".into(),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855".into(),
        ),
        (
            "data".into(),
            "485a584410e070b9d289cb2a75ee695b20860585e15736e6871364f3680e6526".into(),
        ),
    ])
}
pub struct Pattern {
    at: u64,
    end: u64,
    buffer: Arc<AtomicUsize>,
    on_end: Option<Arc<AtomicI64>>,
    deny: Option<Arc<AtomicBool>>,
}
impl Pattern {
    pub fn new(at: u64, size: u64, buffer: Arc<AtomicUsize>) -> Self {
        Self {
            at,
            end: at + size,
            buffer,
            on_end: None,
            deny: None,
        }
    }
    pub fn revoke(mut self, access: Arc<AtomicBool>) -> Self {
        self.deny = Some(access);
        self
    }
    pub fn expire(mut self, clock: Arc<AtomicI64>) -> Self {
        self.on_end = Some(clock);
        self
    }
}
impl AsyncRead for Pattern {
    fn poll_read(
        mut self: Pin<&mut Self>,
        _: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        if self.at == self.end
            && let Some(clock) = self.on_end.take()
        {
            clock.store(1100, Ordering::SeqCst);
        }
        if self.at == self.end
            && let Some(access) = self.deny.take()
        {
            access.store(false, Ordering::SeqCst);
        }
        self.buffer.fetch_max(buffer.remaining(), Ordering::SeqCst);
        let count = (self.end - self.at).min(buffer.remaining() as u64) as usize;
        let bytes = buffer.initialize_unfilled_to(count);
        for (i, b) in bytes.iter_mut().enumerate() {
            *b = ((self.at + i as u64) % 251) as u8;
        }
        self.at += count as u64;
        buffer.advance(count);
        Poll::Ready(Ok(()))
    }
}

pub struct Never;
impl AsyncRead for Never {
    fn poll_read(
        self: Pin<&mut Self>,
        _: &mut Context<'_>,
        _: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        Poll::Pending
    }
}
