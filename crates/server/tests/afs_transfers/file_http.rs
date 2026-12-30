use super::views::support;
use super::*;
use openmis_compatibility::openbis_7_0::records::ReadSettings;
use openmis_coordination::jobs::JobQueue;
use openmis_server::{
    http::ServiceState,
    services::{
        entity_files::EntityFileServices, file_mutations::FileMutationDispatcher,
        file_submissions::FileSubmissionServices, records::RecordServices,
        snapshots::SnapshotServices,
    },
    worker::{DispatchOutcome, JobDispatcher},
};
use std::time::Duration;

struct Http {
    app: axum::Router,
    queue: JobQueue,
    dispatcher: FileMutationDispatcher,
    token: String,
}
impl Http {
    async fn drain(&self, env: &setup::Environment) -> String {
        let claim = Arc::new(
            self.queue
                .claim(1, "file-http-worker", self.dispatcher.kinds())
                .await
                .unwrap()
                .unwrap(),
        );
        env.stop.store(true, std::sync::atomic::Ordering::SeqCst);
        let first = self
            .dispatcher
            .dispatch(self.queue.clone(), claim.clone())
            .await
            .unwrap();
        let id = claim.id().to_owned();
        match first {
            DispatchOutcome::Recovering => {
                let (status, _, pending) = support::send(
                    &self.app,
                    &self.token,
                    "GET",
                    &format!("/api/v1/operations/{id}"),
                    None,
                    &[],
                )
                .await;
                assert_eq!(status, 200, "{pending}");
                assert!(pending.get("result").is_none());
                assert!(matches!(
                    self.dispatcher
                        .dispatch(self.queue.clone(), claim.clone())
                        .await
                        .unwrap(),
                    DispatchOutcome::Completed
                ));
                self.queue.finish(&claim).await.unwrap();
            }
            DispatchOutcome::Completed => {
                self.queue.finish(&claim).await.unwrap();
            }
            DispatchOutcome::Rejected(code) => {
                self.queue.reject(&claim, &code).await.unwrap();
            }
        }
        id
    }
    async fn mutation(
        &self,
        env: &setup::Environment,
        method: &str,
        path: &str,
        key: &str,
        payload: Option<&Value>,
        etag: Option<&str>,
    ) -> Value {
        let key = format!("file-http-intent-{key}");
        let mut headers = vec![("idempotency-key", key.as_str())];
        if let Some(etag) = etag {
            headers.push(("if-match", etag));
        }
        let (status, response_headers, accepted) =
            support::send(&self.app, &self.token, method, path, payload, &headers).await;
        assert_eq!(status, 202, "{accepted}");
        let location = response_headers["location"].to_str().unwrap();
        assert!(accepted.get("result").is_none());
        let duplicate =
            support::send(&self.app, &self.token, method, path, payload, &headers).await;
        assert_eq!(duplicate.0, 202, "{}", duplicate.2);
        assert_eq!(duplicate.2["id"], accepted["id"]);
        let id = self.drain(env).await;
        assert_eq!(accepted["id"], id);
        let (status, _, completed) =
            support::send(&self.app, &self.token, "GET", location, None, &[]).await;
        assert_eq!(status, 200, "{completed}");
        assert_eq!(completed["state"], "completed", "{completed}");
        let replay = support::send(&self.app, &self.token, method, path, payload, &headers).await;
        assert_eq!(replay.0, 202, "{}", replay.2);
        assert_eq!(replay.2["id"], id);
        assert_eq!(replay.2["result"], completed["result"]);
        completed["result"]["value"].clone()
    }
    async fn etag(&self, path: &str) -> String {
        let (status, headers, body) =
            support::send(&self.app, &self.token, "GET", path, None, &[]).await;
        assert_eq!(status, 200, "{body}");
        headers["etag"].to_str().unwrap().into()
    }
}
#[tokio::test]
async fn every_file_write_route_queues_recovers_replays_and_keeps_current_authorization() {
    let env = setup::Environment::new().await;
    let (mut state, queue, admin, observer, _provider) =
        support::state_with_limits(&env.f, 65536, 30).await;
    let (_access, read_pool) = admission::access(&env, None).await;
    ServiceState::attach_records(
        &mut state,
        RecordServices::new(
            read_pool.clone(),
            env.f.access.clone(),
            env.f.publication.clone(),
            env.f.store.clone(),
            ReadSettings {
                max_page_size: 100,
                max_scan: 4096,
                max_native_bytes: 8_388_608,
                deadline: Duration::from_secs(10),
            },
        )
        .unwrap(),
    )
    .unwrap();
    ServiceState::attach_entity_files(
        &mut state,
        EntityFileServices::new(env.f.store.clone(), env.reads.clone(), 2).unwrap(),
    )
    .unwrap();
    ServiceState::attach_snapshots(
        &mut state,
        SnapshotServices::new(
            env.f.store.clone(),
            env.reads.clone(),
            2,
            Duration::from_secs(10),
        )
        .unwrap(),
    )
    .unwrap();
    ServiceState::attach_file_queue(
        &mut state,
        queue.clone(),
        FileSubmissionServices::new(
            env.f.store.clone(),
            env.reads.clone(),
            2,
            Duration::from_secs(10),
        )
        .unwrap(),
    )
    .unwrap();
    let http = Http {
        app: openmis_server::http::app(state),
        queue,
        dispatcher: FileMutationDispatcher::new(
            env.f.store.clone(),
            env.coordinator.clone(),
            env.f.publication.clone(),
            vec![env.file_worker.clone()],
        )
        .unwrap(),
        token: admin,
    };
    let create =
        json!({"owner":{"kind":"objects","id":env.owner},"parent_id":null,"name":"directory ü"});
    let route = "/api/v1/entity-files/directories";
    assert_eq!(
        support::send(&http.app, "", "POST", route, Some(&create), &[])
            .await
            .0,
        401
    );
    let directory = http
        .mutation(&env, "POST", route, "directory", Some(&create), None)
        .await;
    let dir = directory["id"].as_str().unwrap();
    let target =
        json!({"kind":"entity_files","owner":{"kind":"objects","id":env.owner},"parent_id":dir});
    let (transfer, request, upload) = env
        .upload("http-files", target, &[("one", b"one"), ("two", b"two")])
        .await;
    let mutation = env.worker.prepare(request.clone(), upload).await.unwrap();
    env.f
        .publication
        .publish(env.execute(request, mutation, false, &transfer).await)
        .await
        .unwrap();
    let resources = env
        .f
        .store
        .transfer_published_resources(&env.f.actor, &transfer.id)
        .await
        .unwrap()
        .unwrap();
    let file = format!("/api/v1/entity-files/{}", resources[0].id);
    let patch = json!({"description":"From HTTP ü"});
    assert_eq!(
        support::send(
            &http.app,
            &http.token,
            "PATCH",
            &file,
            Some(&patch),
            &[("idempotency-key", "missing-precondition")]
        )
        .await
        .0,
        428
    );
    assert_eq!(
        support::send(
            &http.app,
            &http.token,
            "PATCH",
            &file,
            Some(&patch),
            &[
                ("idempotency-key", "weak-precondition-key"),
                ("if-match", "W/\"weak\"")
            ]
        )
        .await
        .0,
        400
    );
    let etag = http.etag(&file).await;
    http.mutation(
        &env,
        "PATCH",
        &file,
        "annotation",
        Some(&patch),
        Some(&etag),
    )
    .await;
    // A new key with the old revision is accepted as work, then rejected under
    // native locks; replaying the original key above already returned its result.
    let stale = support::send(
        &http.app,
        &http.token,
        "PATCH",
        &file,
        Some(&patch),
        &[
            ("idempotency-key", "stale-new-key-http"),
            ("if-match", &etag),
        ],
    )
    .await;
    assert_eq!(stale.0, 202);
    let id = http.drain(&env).await;
    let failed = support::send(
        &http.app,
        &http.token,
        "GET",
        &format!("/api/v1/operations/{id}"),
        None,
        &[],
    )
    .await;
    assert_eq!(failed.2["error"]["status"], 412, "{}", failed.2);
    let listing = format!("/api/v1/entities/objects/{}/files", env.owner);
    let snapshot_route = format!("/api/v1/entities/objects/{}/snapshots", env.owner);
    let revision = http.etag(&listing).await;
    let snapshot = http
        .mutation(
            &env,
            "POST",
            &snapshot_route,
            "snapshot",
            Some(&json!({"label":"HTTP group"})),
            Some(&revision),
        )
        .await;
    let snapshot_id = snapshot["id"].as_str().unwrap();
    let entries_route = format!("/api/v1/snapshots/{snapshot_id}/entries?limit=1");
    let page = support::send(&http.app, &http.token, "GET", &entries_route, None, &[])
        .await
        .2;
    assert_eq!(page["items"].as_array().unwrap().len(), 1);
    let cursor = page["page"]["next_cursor"].as_str().unwrap();
    let next = format!(
        "{entries_route}&cursor={}",
        url::form_urlencoded::byte_serialize(cursor.as_bytes()).collect::<String>()
    );
    let page2 = support::send(&http.app, &http.token, "GET", &next, None, &[])
        .await
        .2;
    assert_ne!(
        page["items"][0]["logical_path"],
        page2["items"][0]["logical_path"]
    );
    assert_eq!(page2["page"]["has_more"], false);
    let snapshot_path = format!("/api/v1/snapshots/{snapshot_id}");
    let etag = http.etag(&snapshot_path).await;
    http.mutation(
        &env,
        "DELETE",
        &snapshot_path,
        "retire-label",
        None,
        Some(&etag),
    )
    .await;
    let destination = |name| json!({"destination_owner":{"kind":"objects","id":env.owner},"destination_parent_id":null,"name":name});
    let etag = http.etag(&file).await;
    http.mutation(
        &env,
        "POST",
        &format!("{file}/copy"),
        "copy",
        Some(&destination("copy")),
        Some(&etag),
    )
    .await;
    let collision = support::send(
        &http.app,
        &http.token,
        "POST",
        &format!("{file}/copy"),
        Some(&destination("copy")),
        &[
            ("idempotency-key", "file-copy-collision-http"),
            ("if-match", &etag),
        ],
    )
    .await;
    assert_eq!(collision.0, 202);
    let collision_id = http.drain(&env).await;
    let collision = support::send(
        &http.app,
        &http.token,
        "GET",
        &format!("/api/v1/operations/{collision_id}"),
        None,
        &[],
    )
    .await;
    assert_eq!(collision.2["error"]["status"], 409, "{}", collision.2);
    let etag = http.etag(&file).await;
    http.mutation(
        &env,
        "POST",
        &format!("{file}/move"),
        "move",
        Some(&destination("moved")),
        Some(&etag),
    )
    .await;
    let etag = http.etag(&file).await;
    http.mutation(&env, "DELETE", &file, "trash", None, Some(&etag))
        .await;
    let etag = http.etag(&file).await;
    http.mutation(
        &env,
        "POST",
        &format!("{file}/restore"),
        "restore",
        Some(&json!({"destination_parent_id":null})),
        Some(&etag),
    )
    .await;
    let etag = http.etag(&file).await;
    http.mutation(&env, "DELETE", &file, "trash-again", None, Some(&etag))
        .await;
    let etag = http.etag(&file).await;
    http.mutation(
        &env,
        "DELETE",
        &format!("{file}/trash"),
        "purge",
        None,
        Some(&etag),
    )
    .await;
    // Retired metadata and purged bindings remain replayable to the original
    // principal, but another principal cannot inspect that durable receipt.
    assert_eq!(
        support::send(
            &http.app,
            &observer,
            "GET",
            &format!("/api/v1/operations/{id}"),
            None,
            &[]
        )
        .await
        .0,
        404
    );
    let replay_headers = [
        ("idempotency-key", "file-http-intent-purge"),
        ("if-match", etag.as_str()),
    ];
    let purge_path = format!("{file}/trash");
    let retained = support::send(
        &http.app,
        &http.token,
        "DELETE",
        &purge_path,
        None,
        &replay_headers,
    )
    .await;
    assert_eq!(retained.0, 202);
    let receipt_path = format!("/api/v1/operations/{}", retained.2["id"].as_str().unwrap());
    sqlx::query("DELETE FROM role_assignments WHERE pers_id_grantee::text=$1")
        .bind(&env.f.actor)
        .execute(&env.f.native)
        .await
        .unwrap();
    sqlx::query("DELETE FROM authorization_group_persons WHERE pers_id::text=$1")
        .bind(&env.f.actor)
        .execute(&env.f.native)
        .await
        .unwrap();
    assert_eq!(
        support::send(&http.app, &http.token, "GET", &receipt_path, None, &[])
            .await
            .0,
        404
    );
    assert_eq!(
        support::send(
            &http.app,
            &http.token,
            "DELETE",
            &purge_path,
            None,
            &replay_headers
        )
        .await
        .0,
        404
    );
    drop(http);
    read_pool.close().await;
    env.close().await;
}
