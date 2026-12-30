#[path = "transfers/creation.rs"]
mod creation;
#[path = "transfers/publication.rs"]
mod publication;
#[path = "transfers/stopping.rs"]
mod stopping;
// Isolated control-store/service contracts. No native byte-publication claim.
#[path = "../../coordination/tests/support/isolated.rs"]
#[allow(
    dead_code,
    reason = "Shared isolated fixture exposes installation identity."
)]
mod isolated;
use openmis_contracts::{Wire, dto};
use openmis_coordination::{
    control::ControlStore,
    transfers::{ChunkReceipt, Error, Owner},
};
use openmis_domain::transfer::{Limits, State};
use openmis_server::services::transfers::{
    AuthorizedTarget, TransferAccess, TransferServices, TransferSettings,
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
#[derive(Clone)]
struct Access(Arc<AtomicBool>);
impl TransferAccess for Access {
    async fn check_visibility(
        &self,
        _: &str,
        _: &openmis_coordination::transfers::Transfer,
        _: i64,
    ) -> Result<(), Error> {
        if self.0.load(Ordering::SeqCst) {
            Ok(())
        } else {
            Err(Error::NotFound)
        }
    }

    async fn authorize(
        &self,
        _: &str,
        target: &dto::TransferTarget,
        _: i64,
    ) -> Result<AuthorizedTarget, Error> {
        if !self.0.load(Ordering::SeqCst) {
            return Err(Error::NotFound);
        }
        let owner = match target {
            dto::TransferTarget::DatasetRegistration { owner, .. }
            | dto::TransferTarget::EntityFiles { owner, .. } => owner.id.0.clone(),
            _ => "owner".into(),
        };
        Ok(AuthorizedTarget {
            owner: Owner {
                kind: "objects".into(),
                id: owner,
            },
            resource: "storage-fixture".into(),
        })
    }
}
fn settings() -> TransferSettings {
    TransferSettings {
        limits: Limits {
            max_files: 10_000,
            max_total_bytes: u64::MAX,
            max_manifest_bytes: 8_388_608,
        },
        lifetime_seconds: 100,
        max_pending: 100,
        max_concurrent: 8,
        deadline: Duration::from_secs(10),
        epoch: 1,
    }
}
fn request() -> dto::CreateTransferRequest {
    decode(
        json!({"target":{"kind":"dataset_registration","owner":{"kind":"objects","id":"owner"},"type_code":"RAW_DATA","properties":{},"process_context":{"process_id":"p","process_revision":"p:1","node_id":"measure","binding_role":"output","binding":{"schema_release_id":"release","kind":"datasets","type_code":"RAW_DATA"}}},"files":[{"file_key":"empty","logical_path":"Größe/測定.txt","size_bytes":"0"},{"file_key":"data","logical_path":"data","size_bytes":"8388609"}]}),
    )
}
fn decode(v: Value) -> dto::CreateTransferRequest {
    dto::CreateTransferRequest::from_json(&v.to_string()).unwrap()
}
fn service(store: ControlStore, access: Access) -> TransferServices<Access> {
    TransferServices::new(store, access, settings()).unwrap()
}
fn receipt<'a>(
    id: &'a str,
    revision: &'a str,
    index: u64,
    sha: &'a str,
    token: &'a str,
) -> ChunkReceipt<'a> {
    ChunkReceipt {
        actor: "alice",
        id,
        revision,
        index,
        sha256: sha,
        staging_token: token,
        now: 1001,
        epoch: 1,
    }
}
#[tokio::test]
async fn identities_context_replays_and_principal_scoping_survive_restart() {
    let f = isolated::create().await;
    let access = Access(Arc::new(AtomicBool::new(true)));
    let api = service(f.store.clone(), access.clone());
    let request = request();
    let key = "manifest-request-0001";
    let a = api.create("alice", key, &request, 1000).await.unwrap();
    assert_eq!(a.state, State::Created);
    assert_eq!(a.manifest.chunk_count(), 2);
    assert_eq!(a.manifest.files()[1].first_chunk_index, 0);
    let reopened = service(reconnect(&f).await, access.clone());
    let retry = reopened.create("alice", key, &request, 1050).await.unwrap();
    assert_eq!(
        (
            retry.id,
            retry.manifest_revision,
            retry.staging_key,
            retry.expires_at
        ),
        (
            a.id.clone(),
            a.manifest_revision.clone(),
            a.staging_key.clone(),
            1100
        )
    );
    let original = serde_json::to_value(&request).unwrap();
    for path in [
        "/target/owner/id",
        "/target/process_context/process_revision",
        "/files/1/file_key",
        "/files/1/logical_path",
        "/files/1/size_bytes",
    ] {
        let mut changed = original.clone();
        *changed.pointer_mut(path).unwrap() = if path.ends_with("size_bytes") {
            json!("8388610")
        } else {
            json!("changed")
        };
        assert_eq!(
            api.create("alice", key, &decode(changed), 1001)
                .await
                .unwrap_err(),
            Error::Conflict
        );
    }
    let mut reordered = original.clone();
    reordered["files"].as_array_mut().unwrap().reverse();
    assert_eq!(
        api.create("alice", key, &decode(reordered), 1001)
            .await
            .unwrap_err(),
        Error::Conflict
    );
    assert_eq!(
        api.get("bob", &a.id, 1001).await.unwrap_err(),
        Error::NotFound
    );
    assert_ne!(
        api.create("bob", key, &request, 1001).await.unwrap().id,
        a.id
    );
    access.0.store(false, Ordering::SeqCst);
    assert_eq!(
        api.get("alice", &a.id, 1001).await.unwrap_err(),
        Error::NotFound
    );
    assert_eq!(
        f.store.transfer("alice", &a.id).await.unwrap().identity,
        original
    );
    for table in ["process_submission", "operation"] {
        let count: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT count(*) FROM openmis_control.{table}"
        )))
        .fetch_one(&f.admin)
        .await
        .unwrap();
        assert_eq!(count, 0);
    }
    assert!(
        sqlx::query(
            "UPDATE openmis_control.transfer SET identity='{}',version=version+1 WHERE id=$1"
        )
        .bind(&a.id)
        .execute(&f.admin)
        .await
        .is_err()
    );
}
#[tokio::test]
async fn chunk_receipts_are_atomic_bounded_and_immutable() {
    let f = isolated::create().await;
    let api = service(f.store.clone(), Access(Arc::new(AtomicBool::new(true))));
    let a = api
        .create("alice", "chunk-receipt-request", &request(), 1000)
        .await
        .unwrap();
    let checksum = "a".repeat(64);
    let conflict = "b".repeat(64);
    let r = || receipt(&a.id, &a.manifest_revision, 1, &checksum, "stage-one");
    let (one, two) = tokio::join!(
        f.store.record_transfer_chunk(r()),
        f.store.record_transfer_chunk(r())
    );
    assert_eq!(one.unwrap(), two.unwrap());
    assert_eq!(
        f.store
            .transfer("alice", &a.id)
            .await
            .unwrap()
            .received_chunks,
        1
    );
    assert_eq!(
        f.store
            .record_transfer_chunk(receipt(
                &a.id,
                &a.manifest_revision,
                1,
                &conflict,
                "stage-other"
            ))
            .await
            .unwrap_err(),
        Error::Conflict
    );
    assert_eq!(
        f.store
            .record_transfer_chunk(receipt(&a.id, "stale", 0, &checksum, "stage-zero"))
            .await
            .unwrap_err(),
        Error::Precondition
    );
    assert_eq!(
        f.store
            .record_transfer_chunk(receipt(
                &a.id,
                &a.manifest_revision,
                2,
                &checksum,
                "stage-zero"
            ))
            .await
            .unwrap_err(),
        Error::Invalid
    );
    let mut other = r();
    other.actor = "bob";
    assert_eq!(
        f.store.record_transfer_chunk(other).await.unwrap_err(),
        Error::NotFound
    );
    let checksums = BTreeMap::from([
        ("empty".into(), checksum.clone()),
        ("data".into(), checksum.clone()),
    ]);
    assert_eq!(
        f.store
            .seal_transfer("alice", &a.id, &a.manifest_revision, &checksums, 1001, 1)
            .await
            .unwrap_err(),
        Error::Precondition
    );
    f.store
        .record_transfer_chunk(receipt(
            &a.id,
            &a.manifest_revision,
            0,
            &checksum,
            "stage-zero",
        ))
        .await
        .unwrap();
    let page = f
        .store
        .transfer_chunks("alice", &a.id, None, 1)
        .await
        .unwrap();
    assert!(page.has_more);
    assert_eq!(page.chunks[0].chunk.index, 0);
    let tail = f
        .store
        .transfer_chunks("alice", &a.id, Some(0), 1)
        .await
        .unwrap();
    assert!(!tail.has_more);
    assert_eq!(tail.chunks[0].chunk.size_bytes, 1);
    assert!(matches!(
        f.store.transfer_chunks("bob", &a.id, None, 10).await,
        Err(Error::NotFound)
    ));
    let reopened = service(reconnect(&f).await, Access(Arc::new(AtomicBool::new(true))));
    assert_eq!(
        reopened
            .get("alice", &a.id, 1001)
            .await
            .unwrap()
            .received_chunks,
        2
    );
    let staged = f
        .store
        .seal_transfer("alice", &a.id, &a.manifest_revision, &checksums, 1001, 1)
        .await
        .unwrap();
    assert_eq!(staged.state, State::Staged);
    assert_eq!(
        f.store
            .seal_transfer("alice", &a.id, &a.manifest_revision, &checksums, 1001, 1)
            .await
            .unwrap()
            .version,
        staged.version
    );
    let mut different = checksums;
    different.insert("data".into(), conflict);
    assert_eq!(
        f.store
            .seal_transfer("alice", &a.id, &a.manifest_revision, &different, 1001, 1)
            .await
            .unwrap_err(),
        Error::Conflict
    );
    assert!(
        sqlx::query("DELETE FROM openmis_control.transfer_chunk WHERE transfer_id=$1")
            .bind(&a.id)
            .execute(&f.admin)
            .await
            .is_err()
    );
    assert!(
        sqlx::query(
            "UPDATE openmis_control.transfer_verification SET checksums='{}' WHERE transfer_id=$1"
        )
        .bind(&a.id)
        .execute(&f.admin)
        .await
        .is_err()
    );
}
#[tokio::test]
async fn expiry_cancellation_and_generation_fences_preserve_recorded_progress() {
    let f = isolated::create().await;
    let access = Access(Arc::new(AtomicBool::new(true)));
    let api = service(f.store.clone(), access.clone());
    let a = api
        .create("alice", "expiry-request-0001", &request(), 1000)
        .await
        .unwrap();
    let checksum = "a".repeat(64);
    let mut expired = receipt(&a.id, &a.manifest_revision, 0, &checksum, "expired");
    expired.now = 1100;
    assert_eq!(
        f.store.record_transfer_chunk(expired).await.unwrap_err(),
        Error::Expired
    );
    assert_eq!(
        f.store
            .stop_transfer("alice", &a.id, true, 1099, 1)
            .await
            .unwrap_err(),
        Error::Precondition
    );
    assert_eq!(
        f.store
            .stop_transfer("alice", &a.id, true, 1100, 1)
            .await
            .unwrap()
            .state,
        State::Expired
    );
    assert_eq!(
        f.store
            .stop_transfer("alice", &a.id, true, 1101, 1)
            .await
            .unwrap()
            .state,
        State::Expired
    );
    let b = api
        .create("alice", "cancel-request-0001", &request(), 1000)
        .await
        .unwrap();
    f.store
        .record_transfer_chunk(receipt(
            &b.id,
            &b.manifest_revision,
            0,
            &checksum,
            "accepted",
        ))
        .await
        .unwrap();
    assert_eq!(
        f.store
            .stop_transfer("alice", &b.id, false, 1002, 1)
            .await
            .unwrap()
            .state,
        State::Cancelled
    );
    assert_eq!(
        f.store
            .transfer_chunks("alice", &b.id, None, 10)
            .await
            .unwrap()
            .chunks
            .len(),
        1
    );
    assert_eq!(
        f.store
            .record_transfer_chunk(receipt(&b.id, &b.manifest_revision, 1, &checksum, "later"))
            .await
            .unwrap_err(),
        Error::Precondition
    );
    sqlx::query("UPDATE openmis_control.installation SET epoch=2 WHERE singleton")
        .execute(&f.admin)
        .await
        .unwrap();
    assert_eq!(
        api.create("alice", "stale-request-0001", &request(), 1000)
            .await
            .unwrap_err(),
        Error::StaleOwner
    );
    assert_eq!(
        f.store
            .stop_transfer("alice", &b.id, false, 1002, 1)
            .await
            .unwrap_err(),
        Error::StaleOwner
    );
    assert_eq!(
        api.get("alice", &b.id, 1002).await.unwrap().state,
        State::Cancelled
    );
}

#[tokio::test]
async fn admission_bounds_and_invalid_requests_leave_no_partial_manifest() {
    let f = isolated::create().await;
    let access = Access(Arc::new(AtomicBool::new(true)));
    let mut bounded = settings();
    bounded.max_pending = 1;
    let api = TransferServices::new(f.store.clone(), access.clone(), bounded).unwrap();
    let request = request();
    let first = api
        .create("alice", "bounded-request-0001", &request, 1000)
        .await
        .unwrap();
    assert_eq!(
        api.create("alice", "bounded-request-0002", &request, 1000)
            .await
            .unwrap_err(),
        Error::Capacity
    );
    assert_eq!(
        api.create("alice", "bounded-request-0001", &request, 1000)
            .await
            .unwrap()
            .id,
        first.id
    );
    let mut invalid = request.clone();
    invalid.files[0].logical_path = "../escape".into();
    access.0.store(false, Ordering::SeqCst);
    assert_eq!(
        api.create("alice", "invalid-request-0001", &invalid, 1000)
            .await
            .unwrap_err(),
        Error::Invalid
    );
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM openmis_control.transfer")
        .fetch_one(&f.admin)
        .await
        .unwrap();
    assert_eq!(count, 1);
    for (table, privilege) in [
        ("transfer", "DELETE"),
        ("transfer_chunk", "UPDATE"),
        ("transfer_chunk", "DELETE"),
        ("transfer_verification", "UPDATE"),
        ("transfer_verification", "DELETE"),
    ] {
        let allowed: bool =
            sqlx::query_scalar("SELECT has_table_privilege('fixture_runtime',$1,$2)")
                .bind(format!("openmis_control.{table}"))
                .bind(privilege)
                .fetch_one(&f.admin)
                .await
                .unwrap();
        assert!(!allowed, "{table} {privilege}");
    }
}
async fn reconnect(f: &isolated::IsolatedStore) -> ControlStore {
    let database: String = sqlx::query_scalar("SELECT current_database()")
        .fetch_one(&f.admin)
        .await
        .unwrap();
    let mut endpoint =
        url::Url::parse(&std::env::var("OPENMIS_CONTROL_RUNTIME_TEST_URL").unwrap()).unwrap();
    endpoint.set_path(&database);
    ControlStore::connect(
        openmis_coordination::control::DatabaseConfig::new(
            endpoint.to_string(),
            database,
            std::env::var("OPENMIS_CONTROL_RUNTIME_TEST_ROLE").unwrap(),
            4,
        )
        .unwrap(),
    )
    .await
    .unwrap()
}
