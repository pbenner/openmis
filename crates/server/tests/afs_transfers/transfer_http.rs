//! T105 transport against isolated native/control databases and real session checks.
use super::{views::support, *};
use openmis_coordination::jobs::JobQueue;
use openmis_server::{
    http::ServiceState,
    services::{
        chunks::{ChunkServices, ChunkSettings},
        transfer_publication::TransferDispatcher,
        transfers::{
            NativeTransferAccess, TransferHttpServices, TransferServices, TransferSettings,
        },
    },
    worker::{DispatchOutcome, JobDispatcher},
};
use sha2::{Digest, Sha256};
use std::time::Duration;
#[path = "transfer_http/dataset.rs"]
mod dataset;
#[path = "transfer_http/streaming.rs"]
mod streaming;
struct Http {
    app: axum::Router,
    queue: JobQueue,
    dispatcher: TransferDispatcher<NativeTransferAccess>,
    token: String,
}
impl Http {
    async fn create(&self, key: &str, body: &Value) -> (Value, String) {
        let response = support::send(
            &self.app,
            &self.token,
            "POST",
            "/api/v1/transfers",
            Some(body),
            &[("idempotency-key", key)],
        )
        .await;
        assert_eq!(response.0, 202, "{}", response.2);
        assert_eq!(response.2["state"], "completed", "{}", response.2);
        assert_eq!(response.2["result"]["kind"], "transfer");
        let replay = support::send(
            &self.app,
            &self.token,
            "POST",
            "/api/v1/transfers",
            Some(body),
            &[("idempotency-key", key)],
        )
        .await;
        assert_eq!(replay.0, 202, "{}", replay.2);
        assert_eq!(replay.2["id"], response.2["id"]);
        (
            response.2["result"]["value"].clone(),
            response.1["location"].to_str().unwrap().into(),
        )
    }
    async fn finalize(
        &self,
        env: &setup::Environment,
        transfer: &Value,
        checksums: Value,
        key: &str,
    ) -> Value {
        let path = format!(
            "/api/v1/transfers/{}/finalize",
            transfer["id"].as_str().unwrap()
        );
        let body = json!({"manifest_revision":transfer["revision"],"file_checksums":checksums});
        let etag = format!("\"{}\"", transfer["revision"].as_str().unwrap());
        let headers = [("idempotency-key", key), ("if-match", etag.as_str())];
        let initial =
            support::send(&self.app, &self.token, "POST", &path, Some(&body), &headers).await;
        assert_eq!(initial.0, 202, "{}", initial.2);
        let location = initial.1["location"].to_str().unwrap();
        let duplicate =
            support::send(&self.app, &self.token, "POST", &path, Some(&body), &headers).await;
        assert_eq!(duplicate.0, 202, "{}", duplicate.2);
        assert_eq!(duplicate.2["id"], initial.2["id"]);
        let claim = Arc::new(
            self.queue
                .claim(1, "transfer-http-worker", self.dispatcher.kinds())
                .await
                .unwrap()
                .unwrap(),
        );
        env.stop.store(true, std::sync::atomic::Ordering::SeqCst);
        let outcome = self
            .dispatcher
            .dispatch(self.queue.clone(), claim.clone())
            .await
            .unwrap();
        assert!(matches!(outcome, DispatchOutcome::Recovering));
        let pending = support::send(&self.app, &self.token, "GET", location, None, &[]).await;
        assert_eq!(pending.0, 200, "{}", pending.2);
        assert!(pending.2.get("result").is_none());
        let status_path = format!("/api/v1/transfers/{}", transfer["id"].as_str().unwrap());
        let pending_status =
            support::send(&self.app, &self.token, "GET", &status_path, None, &[]).await;
        assert_eq!(pending_status.0, 200, "{}", pending_status.2);
        assert_eq!(pending_status.2["state"], "publishing");
        assert_eq!(pending_status.2["published_resources"], json!([]));
        let cancel = support::send(
            &self.app,
            &self.token,
            "DELETE",
            &status_path,
            None,
            &[
                ("idempotency-key", "late-transfer-http-cancel"),
                ("if-match", etag.as_str()),
            ],
        )
        .await;
        assert_eq!(cancel.0, 409, "{}", cancel.2);
        assert!(matches!(
            self.dispatcher
                .dispatch(self.queue.clone(), claim.clone())
                .await
                .unwrap(),
            DispatchOutcome::Completed
        ));
        self.queue.finish(&claim).await.unwrap();
        let replay =
            support::send(&self.app, &self.token, "POST", &path, Some(&body), &headers).await;
        assert_eq!(replay.0, 202, "{}", replay.2);
        assert_eq!(replay.2["id"], initial.2["id"]);
        assert_eq!(replay.2["state"], "completed", "{}", replay.2);
        replay.2["result"]["value"].clone()
    }
}
fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
#[tokio::test]
async fn six_transfer_routes_stream_resume_publish_recover_and_replay_with_current_access() {
    let clock: Arc<dyn Fn() -> i64 + Send + Sync> = Arc::new(|| chrono::Utc::now().timestamp());
    let env = setup::Environment::with_limits(clock.clone(), 9 * 1024 * 1024).await;
    let (mut state, queue, admin, observer, _provider) =
        support::state_with_limits(&env.f, 65536, 45).await;
    let (access, read_pool) = admission::access(&env, None).await;
    let services = Arc::new(
        TransferServices::new(
            env.f.store.clone(),
            access,
            TransferSettings {
                limits: openmis_domain::transfer::Limits {
                    max_files: 16,
                    max_total_bytes: 16 * 1024 * 1024,
                    max_manifest_bytes: 65536,
                },
                lifetime_seconds: 300,
                max_pending: 16,
                max_concurrent: 4,
                deadline: Duration::from_secs(10),
                epoch: 1,
            },
        )
        .unwrap(),
    );
    let chunks = Arc::new(
        ChunkServices::new(
            services,
            vec![env.driver.clone()],
            ChunkSettings {
                max_concurrent: 2,
                max_verifications: 1,
                chunk_deadline: Duration::from_secs(30),
                verification_deadline: Duration::from_secs(30),
            },
            clock.clone(),
        )
        .await
        .unwrap(),
    );
    ServiceState::attach_transfers(
        &mut state,
        Arc::new(TransferHttpServices::new(chunks.clone())),
        queue.clone(),
    )
    .unwrap();
    let http = Http {
        app: openmis_server::http::app(state),
        queue,
        token: admin,
        dispatcher: TransferDispatcher::new(
            env.f.store.clone(),
            env.coordinator.clone(),
            env.f.publication.clone(),
            chunks,
            vec![dataset::worker(&env, clock).await],
            vec![env.worker.clone()],
        )
        .unwrap(),
    };
    let large = vec![0xA7u8; 8 * 1024 * 1024 + 7];
    let input = json!({"target":{"kind":"entity_files","owner":{"kind":"objects","id":env.owner},"parent_id":null},"files":[{"file_key":"data","logical_path":"raw ü.bin","size_bytes":large.len().to_string()},{"file_key":"other","logical_path":"small","size_bytes":"2"},{"file_key":"empty","logical_path":"empty","size_bytes":"0"}]});
    assert_eq!(
        support::send(
            &http.app,
            "",
            "POST",
            "/api/v1/transfers",
            Some(&input),
            &[]
        )
        .await
        .0,
        401
    );
    let (transfer, creation_receipt) = http.create("transfer-http-create-0001", &input).await;
    let id = transfer["id"].as_str().unwrap();
    let path = format!("/api/v1/transfers/{id}");
    let etag = format!("\"{}\"", transfer["revision"].as_str().unwrap());
    let status = support::send(&http.app, &http.token, "GET", &path, None, &[]).await;
    assert_eq!(status.0, 200, "{}", status.2);
    assert_eq!(status.1["etag"], etag);
    assert_eq!(status.2, transfer);
    assert_eq!(
        support::send(&http.app, &observer, "GET", &path, None, &[])
            .await
            .0,
        404
    );
    streaming::exercise(&http, &env, id, &large).await;
    let chunks_path = format!("{path}/chunks?limit=1");
    let first = support::send(&http.app, &http.token, "GET", &chunks_path, None, &[]).await;
    assert_eq!(first.0, 200, "{}", first.2);
    assert_eq!(first.2["items"][0]["index"], "0");
    let cursor = first.2["page"]["next_cursor"].as_str().unwrap();
    let second_path = format!("{chunks_path}&cursor={cursor}");
    let second = support::send(&http.app, &http.token, "GET", &second_path, None, &[]).await;
    assert_eq!(second.0, 200, "{}", second.2);
    assert_eq!(second.2["items"][0]["index"], "1");
    assert_eq!(
        support::send(
            &http.app,
            &http.token,
            "GET",
            &format!("{path}/chunks?limit=2&cursor={cursor}"),
            None,
            &[]
        )
        .await
        .0,
        400
    );
    assert_eq!(
        streaming::put(
            &http.app,
            &http.token,
            (id, "2"),
            b"ok".to_vec(),
            Some(2),
            &digest(b"ok"),
            &[]
        )
        .await
        .0,
        204
    );
    assert_eq!(
        support::send(&http.app, &http.token, "GET", &second_path, None, &[])
            .await
            .0,
        409
    );
    let complete = json!({"manifest_revision":transfer["revision"],"file_checksums":[{"file_key":"data","sha256":digest(&large)},{"file_key":"other","sha256":digest(b"ok")},{"file_key":"empty","sha256":digest(b"")}]});
    let final_path = format!("{path}/finalize");
    assert_eq!(
        support::send(
            &http.app,
            &http.token,
            "POST",
            &final_path,
            Some(&complete),
            &[("idempotency-key", "missing-transfer-revision")]
        )
        .await
        .0,
        428
    );
    assert_eq!(
        support::send(
            &http.app,
            &http.token,
            "POST",
            &final_path,
            Some(&complete),
            &[
                ("idempotency-key", "stale-transfer-revision"),
                ("if-match", "\"stale\"")
            ]
        )
        .await
        .0,
        412
    );
    let mut stale_body = complete.clone();
    stale_body["manifest_revision"] = json!("stale");
    assert_eq!(
        support::send(
            &http.app,
            &http.token,
            "POST",
            &final_path,
            Some(&stale_body),
            &[
                ("idempotency-key", "stale-manifest-revision"),
                ("if-match", &etag)
            ]
        )
        .await
        .0,
        412
    );
    let published = http
        .finalize(
            &env,
            &transfer,
            complete["file_checksums"].clone(),
            "transfer-http-finalize-0001",
        )
        .await;
    assert_eq!(published["state"], "committed");
    assert_eq!(
        published["published_resources"].as_array().unwrap().len(),
        3
    );
    let status = support::send(&http.app, &http.token, "GET", &path, None, &[]).await;
    assert_eq!(status.2, published);
    let creation = support::send(&http.app, &http.token, "GET", &creation_receipt, None, &[]).await;
    assert_eq!(creation.2["result"]["value"], transfer);
    // Replace the uploaded object; creation/finalization retries must outlive the old revision.
    let resources = env
        .f
        .store
        .transfer_published_resources(&env.f.actor, id)
        .await
        .unwrap()
        .unwrap();
    let selected = env
        .reads
        .resolve(
            &env.f.actor,
            chrono::Utc::now().timestamp(),
            &resources[0].id,
        )
        .await
        .unwrap();
    let replacement = json!({"target":{"kind":"entity_file_replacement","file_id":selected.entry.binding.id,"expected_revision":selected.entry.revision},"files":[{"file_key":"replacement","logical_path":"ignored-name","size_bytes":"3"}]});
    let (replacing, _) = http
        .create("transfer-http-replace-0001", &replacement)
        .await;
    assert_eq!(
        streaming::put(
            &http.app,
            &http.token,
            (replacing["id"].as_str().unwrap(), "0"),
            b"new".to_vec(),
            Some(3),
            &digest(b"new"),
            &[]
        )
        .await
        .0,
        204
    );
    http.finalize(
        &env,
        &replacing,
        json!([{"file_key":"replacement","sha256":digest(b"new")}]),
        "transfer-http-replace-final",
    )
    .await;
    let replay = http
        .create("transfer-http-replace-0001", &replacement)
        .await
        .0;
    assert_eq!(replay, replacing);
    dataset::exercise(&http, &env).await;
    // Cancellation retains creation receipts and never publishes files.
    let cancelled = http.create("transfer-http-cancel-create", &input).await.0;
    streaming::session_changes(&http, &env, cancelled["id"].as_str().unwrap(), &large).await;
    let cancelled_path = format!("/api/v1/transfers/{}", cancelled["id"].as_str().unwrap());
    let cancelled_etag = format!("\"{}\"", cancelled["revision"].as_str().unwrap());
    let headers = [
        ("idempotency-key", "transfer-http-cancel-0001"),
        ("if-match", cancelled_etag.as_str()),
    ];
    let stop = support::send(
        &http.app,
        &http.token,
        "DELETE",
        &cancelled_path,
        None,
        &headers,
    )
    .await;
    assert_eq!(stop.0, 202, "{}", stop.2);
    assert_eq!(stop.2["result"]["value"]["state"], "cancelled");
    let repeat = support::send(
        &http.app,
        &http.token,
        "DELETE",
        &cancelled_path,
        None,
        &headers,
    )
    .await;
    assert_eq!(repeat.0, 202, "{}", repeat.2);
    assert_eq!(repeat.2["id"], stop.2["id"]);
    assert_eq!(
        http.create("transfer-http-cancel-create", &input).await.0,
        cancelled
    );
    sqlx::query("DELETE FROM role_assignments WHERE pers_id_grantee=$1")
        .bind(env.f.actor.parse::<i64>().unwrap())
        .execute(&env.f.native)
        .await
        .unwrap();
    sqlx::query("DELETE FROM authorization_group_persons WHERE pers_id=$1")
        .bind(env.f.actor.parse::<i64>().unwrap())
        .execute(&env.f.native)
        .await
        .unwrap();
    assert_eq!(
        support::send(&http.app, &http.token, "GET", &path, None, &[])
            .await
            .0,
        404
    );
    assert_eq!(
        support::send(&http.app, &http.token, "GET", &creation_receipt, None, &[])
            .await
            .0,
        404
    );
    assert_eq!(
        support::send(
            &http.app,
            &http.token,
            "POST",
            "/api/v1/transfers",
            Some(&input),
            &[("idempotency-key", "transfer-http-create-0001")]
        )
        .await
        .0,
        404
    );
    drop(http);
    read_pool.close().await;
    env.close().await;
}
