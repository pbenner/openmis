use super::*;
use axum::{
    body::{Body, Bytes, to_bytes},
    http::{Request, StatusCode},
};
use std::{
    io,
    sync::atomic::{AtomicUsize, Ordering},
};
use tower::ServiceExt;
fn request(
    token: &str,
    id: &str,
    index: &str,
    length: Option<u64>,
    sha: &str,
    extra: &[(&str, &str)],
    body: Body,
) -> Request<Body> {
    let mut b = Request::builder()
        .method("PUT")
        .uri(format!("/api/v1/transfers/{id}/chunks/{index}"));
    if !token.is_empty() {
        b = b.header("authorization", format!("Bearer {token}"));
    }
    if let Some(size) = length {
        b = b.header("content-length", size.to_string());
    }
    b = b
        .header("content-type", "application/octet-stream")
        .header("x-chunk-sha256", sha);
    for (name, value) in extra {
        b = b.header(*name, *value);
    }
    b.body(body).unwrap()
}
pub(super) async fn put(
    app: &axum::Router,
    token: &str,
    target: (&str, &str),
    bytes: Vec<u8>,
    length: Option<u64>,
    sha: &str,
    extra: &[(&str, &str)],
) -> (StatusCode, Value) {
    let (id, index) = target;
    let response = app
        .clone()
        .oneshot(request(
            token,
            id,
            index,
            length,
            sha,
            extra,
            Body::from(bytes),
        ))
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 65536).await.unwrap();
    (
        status,
        if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap()
        },
    )
}
struct Gated {
    bytes: Arc<Vec<u8>>,
    at: usize,
    began: Arc<tokio::sync::Notify>,
    release: Arc<tokio::sync::Notify>,
    polls: Arc<AtomicUsize>,
}
fn gated(input: Gated) -> Body {
    Body::from_stream(futures_util::stream::unfold(input, |mut s| async move {
        if s.at == s.bytes.len() {
            return None;
        }
        if s.at == 65_536 {
            s.began.notify_one();
            s.release.notified().await;
        }
        let end = (s.at + 65_536).min(s.bytes.len());
        let bytes = Bytes::copy_from_slice(&s.bytes[s.at..end]);
        s.at = end;
        s.polls.fetch_add(1, Ordering::SeqCst);
        Some((Ok::<_, io::Error>(bytes), s))
    }))
}
pub(super) async fn exercise(http: &Http, env: &setup::Environment, id: &str, all: &[u8]) {
    let short = &all[8 * 1024 * 1024..];
    let sha = digest(short);
    for (data, len, hash, extra, status) in [
        (short.to_vec(), None, sha.clone(), vec![], 411),
        (short.to_vec(), Some(8_388_609), sha.clone(), vec![], 413),
        (short.to_vec(), Some(7), "bad".into(), vec![], 400),
        (short.to_vec(), Some(7), "0".repeat(64), vec![], 400),
        (short[..6].to_vec(), Some(7), sha.clone(), vec![], 400),
        ([short, &[1]].concat(), Some(7), sha.clone(), vec![], 400),
        (
            short.to_vec(),
            Some(7),
            sha.clone(),
            vec![("if-match", "\"wrong\"")],
            400,
        ),
        (
            short.to_vec(),
            Some(7),
            sha.clone(),
            vec![("content-length", "7")],
            400,
        ),
        (
            short.to_vec(),
            Some(7),
            sha.clone(),
            vec![("transfer-encoding", "chunked")],
            400,
        ),
    ] {
        let response = put(&http.app, &http.token, (id, "1"), data, len, &hash, &extra).await;
        assert_eq!(response.0.as_u16(), status, "{}", response.1);
    }
    let polled = Arc::new(AtomicUsize::new(0));
    let count = polled.clone();
    let body = Body::from_stream(futures_util::stream::once(async move {
        count.fetch_add(1, Ordering::SeqCst);
        Ok::<_, io::Error>(Bytes::from_static(b"secret"))
    }));
    let response = http
        .app
        .clone()
        .oneshot(request("", id, "1", Some(7), &sha, &[], body))
        .await
        .unwrap();
    assert_eq!(response.status(), 401);
    assert_eq!(polled.load(Ordering::SeqCst), 0);
    assert_eq!(
        env.f
            .store
            .transfer(&env.f.actor, id)
            .await
            .unwrap()
            .received_chunks,
        0
    );
    // Two consumers pause after one frame; no acknowledgement is recorded and
    // a third request is rejected without pulling any payload frame.
    let large = Arc::new(all[..8 * 1024 * 1024].to_vec());
    let mut workers = Vec::new();
    let mut releases = Vec::new();
    for _ in 0..2 {
        let began = Arc::new(tokio::sync::Notify::new());
        let release = Arc::new(tokio::sync::Notify::new());
        let polls = Arc::new(AtomicUsize::new(0));
        let body = gated(Gated {
            bytes: large.clone(),
            at: 0,
            began: began.clone(),
            release: release.clone(),
            polls: polls.clone(),
        });
        let app = http.app.clone();
        let req = request(
            &http.token,
            id,
            "0",
            Some(8_388_608),
            &digest(&large),
            &[],
            body,
        );
        workers.push(tokio::spawn(async move { app.oneshot(req).await.unwrap() }));
        tokio::time::timeout(Duration::from_secs(10), began.notified())
            .await
            .unwrap();
        assert_eq!(polls.load(Ordering::SeqCst), 1);
        releases.push(release);
    }
    assert_eq!(
        env.f
            .store
            .transfer(&env.f.actor, id)
            .await
            .unwrap()
            .received_chunks,
        0
    );
    let third = Arc::new(AtomicUsize::new(0));
    let count = third.clone();
    let body = Body::from_stream(futures_util::stream::once(async move {
        count.fetch_add(1, Ordering::SeqCst);
        Ok::<_, io::Error>(Bytes::from_static(b"1234567"))
    }));
    let response = http
        .app
        .clone()
        .oneshot(request(&http.token, id, "1", Some(7), &sha, &[], body))
        .await
        .unwrap();
    assert_eq!(response.status(), 503);
    assert_eq!(third.load(Ordering::SeqCst), 0);
    for release in releases {
        release.notify_one();
    }
    for worker in workers {
        let response = worker.await.unwrap();
        let status = response.status();
        let bytes = to_bytes(response.into_body(), 65536).await.unwrap();
        assert_eq!(status, 204, "{}", String::from_utf8_lossy(&bytes));
    }
    assert_eq!(
        env.f
            .store
            .transfer(&env.f.actor, id)
            .await
            .unwrap()
            .received_chunks,
        1
    );
    assert_eq!(
        put(
            &http.app,
            &http.token,
            (id, "0"),
            vec![],
            Some(8_388_608),
            &"0".repeat(64),
            &[]
        )
        .await
        .0,
        409
    );
    assert_eq!(
        put(
            &http.app,
            &http.token,
            (id, "1"),
            short.to_vec(),
            Some(7),
            &sha,
            &[]
        )
        .await
        .0,
        204
    );
    assert_eq!(
        put(
            &http.app,
            &http.token,
            (id, "1"),
            short.to_vec(),
            Some(7),
            &sha,
            &[]
        )
        .await
        .0,
        204
    );
}

pub(super) async fn session_changes(http: &Http, env: &setup::Environment, id: &str, all: &[u8]) {
    use openmis_coordination::sessions::{AuthLimits, SessionIssue};
    use openmis_server::auth::sessions::{random_secret, token_digest};
    let mut credentials = Vec::new();
    for mode in ["cookie", "bearer"] {
        let token = random_secret();
        let session = random_secret();
        let csrf = random_secret();
        env.f
            .store
            .issue_session(
                SessionIssue {
                    id: session.clone(),
                    identity_id: env.f.actor.clone(),
                    provider_id: "model-http".into(),
                    provider_subject: "admin".into(),
                    mode: mode.into(),
                    token_digest: token_digest(&token),
                    csrf_secret: csrf.clone(),
                    ttl_seconds: 300,
                    identity_expires_at: None,
                },
                AuthLimits {
                    max_sessions: 100,
                    max_sessions_per_identity: 10,
                    max_challenges: 10,
                },
            )
            .await
            .unwrap();
        credentials.push((token, session, csrf));
    }
    let (token, _, csrf) = &credentials[0];
    let cookie = format!("__Host-openmis={token}");
    let short = &all[8 * 1024 * 1024..];
    let sha = digest(short);
    let polled = Arc::new(AtomicUsize::new(0));
    let count = polled.clone();
    let body = Body::from_stream(futures_util::stream::once(async move {
        count.fetch_add(1, Ordering::SeqCst);
        Ok::<_, io::Error>(Bytes::from_static(b"ignored"))
    }));
    let response = http
        .app
        .clone()
        .oneshot(request(
            "",
            id,
            "1",
            Some(7),
            &sha,
            &[("cookie", &cookie), ("origin", support::ORIGIN)],
            body,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), 403);
    assert_eq!(polled.load(Ordering::SeqCst), 0);
    let response = put(
        &http.app,
        "",
        (id, "1"),
        short.to_vec(),
        Some(7),
        &sha,
        &[
            ("cookie", &cookie),
            ("origin", support::ORIGIN),
            ("x-csrf-token", csrf),
        ],
    )
    .await;
    assert_eq!(response.0, 204, "{}", response.1);
    let (token, session, _) = &credentials[1];
    let large = Arc::new(all[..8 * 1024 * 1024].to_vec());
    let began = Arc::new(tokio::sync::Notify::new());
    let release = Arc::new(tokio::sync::Notify::new());
    let polls = Arc::new(AtomicUsize::new(0));
    let body = gated(Gated {
        bytes: large.clone(),
        at: 0,
        began: began.clone(),
        release: release.clone(),
        polls: polls.clone(),
    });
    let req = request(token, id, "0", Some(8_388_608), &digest(&large), &[], body);
    let app = http.app.clone();
    let worker = tokio::spawn(async move { app.oneshot(req).await.unwrap() });
    tokio::time::timeout(Duration::from_secs(10), began.notified())
        .await
        .unwrap();
    env.f.store.revoke_session(session).await.unwrap();
    release.notify_one();
    let response = worker.await.unwrap();
    assert_eq!(response.status(), 503);
    assert!(polls.load(Ordering::SeqCst) <= 2);
    assert_eq!(
        env.f
            .store
            .transfer(&env.f.actor, id)
            .await
            .unwrap()
            .received_chunks,
        1
    );
}
