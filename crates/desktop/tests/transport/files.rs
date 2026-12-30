use super::{Server, Store, capabilities};
use openmis_desktop::{
    Error,
    credentials::{CredentialKey, SecretStore},
    transfers::{CHUNK_BYTES, jobs::Snapshot},
    transport::NativeClient,
};
use openmis_ui::transport::transfers::Download;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
mod streaming;
fn enabled() -> String {
    let mut value: Value = serde_json::from_str(&capabilities("1")).unwrap();
    value["operations"] = json!([
        "get_transfer",
        "list_transfer_chunks",
        "put_transfer_chunk",
        "download_entity_file"
    ]);
    value.to_string()
}
async fn client(server: &Server) -> Arc<NativeClient<Store>> {
    let store = Store::default();
    store
        .write(
            &CredentialKey::new("instance", &server.profile()).unwrap(),
            "file-session-token",
        )
        .unwrap();
    let client = Arc::new(NativeClient::new(server.profile(), "instance", store).unwrap());
    client
        .request(server.request("GET", "capabilities", None))
        .await
        .unwrap();
    client
}
async fn wait(client: &NativeClient<Store>, job: &str) -> Snapshot {
    tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            let state = client.jobs.snapshot(job).unwrap();
            if state.state != "running" {
                return state;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap()
}
fn manifest(size: u64, received: u64) -> String {
    json!({"id":"transfer","revision":"manifest:1","target":{"kind":"entity_files","owner":{"kind":"objects","id":"owner"},"parent_id":null},"state":"uploading","chunk_bytes":CHUNK_BYTES,"files":[{"file_key":"file","logical_path":"source ü.bin","size_bytes":size.to_string(),"first_chunk_index":"0","chunk_count":size.div_ceil(CHUNK_BYTES).to_string()}],"received_chunks":received.to_string(),"expires_at":"2030-01-01T00:00:00Z","published_resources":[]}).to_string()
}
#[tokio::test]
async fn native_upload_resumes_verified_chunks_and_returns_only_checksums_and_progress() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("source ü.bin");
    let first = vec![b'a'; CHUNK_BYTES as usize];
    let mut bytes = first.clone();
    bytes.extend_from_slice(b"tail");
    std::fs::write(&path, &bytes).unwrap();
    let digest = format!("{:x}", Sha256::digest(&first));
    let size = bytes.len() as u64;
    let puts = Arc::new(AtomicU64::new(0));
    let observed = puts.clone();
    let server = Server::new(Box::new(move |request| {
        assert!(request.contains("authorization: Bearer file-session-token"));
        if request.starts_with("GET /api/v1/capabilities ") {
            return (200, vec![], enabled());
        }
        if request.starts_with("GET /api/v1/transfers/transfer ") {
            return (
                200,
                vec![("ETag".into(), "\"manifest:1\"".into())],
                manifest(size, 1),
            );
        }
        if request.starts_with("GET /api/v1/transfers/transfer/chunks?") {
            return (200,vec![],json!({"items":[{"index":"0","file_key":"file","file_offset_bytes":"0","size_bytes":CHUNK_BYTES.to_string(),"sha256":digest,"received_at":"2026-12-30T00:00:00Z"}],"page":{"has_more":false,"next_cursor":null}}).to_string());
        }
        assert!(request.starts_with("PUT /api/v1/transfers/transfer/chunks/1 "));
        assert_eq!(request.split_once("\r\n\r\n").unwrap().1, "tail");
        assert!(request.contains(&format!("x-chunk-sha256: {:x}", Sha256::digest(b"tail"))));
        observed.fetch_add(1, Ordering::SeqCst);
        (204, vec![], String::new())
    }));
    let client = client(&server).await;
    let selected = client
        .approve_files(vec![path.clone()], false)
        .await
        .unwrap();
    let job = client
        .begin_upload("transfer".into(), vec![selected[0].handle.clone()])
        .unwrap();
    let state = wait(&client, &job).await;
    assert_eq!(state.state, "completed", "{:?}", state.error);
    assert_eq!(state.peak_payload_buffer_bytes, CHUNK_BYTES.to_string());
    assert_eq!(puts.load(Ordering::SeqCst), 1);
    assert_eq!(
        state.result.as_ref().unwrap().file_checksums[0].sha256,
        format!("{:x}", Sha256::digest(&bytes))
    );
    let ipc = serde_json::to_string(&state).unwrap();
    assert!(ipc.len() < 2048);
    assert!(!ipc.contains(root.path().to_str().unwrap()));
    assert!(!ipc.contains("file-session-token"));
    assert!(!ipc.contains("tail"));
    client.jobs.forget(&job).unwrap();
    bytes[0] = b'z';
    std::fs::write(&path, &bytes).unwrap();
    let selected = client.approve_files(vec![path], false).await.unwrap();
    let job = client
        .begin_upload("transfer".into(), vec![selected[0].handle.clone()])
        .unwrap();
    let state = wait(&client, &job).await;
    assert_eq!(state.state, "failed");
    assert!(state.error.unwrap().contains("differs"));
    assert_eq!(puts.load(Ordering::SeqCst), 1);
}
fn download_server(content: String, wrong_digest: bool) -> Server {
    let digest = if wrong_digest {
        "a".repeat(64)
    } else {
        format!("{:x}", Sha256::digest(content.as_bytes()))
    };
    Server::new(Box::new(move |request| {
        if request.starts_with("GET /api/v1/capabilities ") {
            return (200, vec![], enabled());
        }
        if request.starts_with("GET /api/v1/auth/session ") {
            return (401, vec![], "{}".into());
        }
        assert!(request.starts_with("GET /api/v1/entity-files/file/content?version=version-one "));
        let range = request
            .lines()
            .find_map(|line| line.strip_prefix("range: bytes="))
            .unwrap();
        let (first, last) = range.split_once('-').unwrap();
        let first: usize = first.parse().unwrap();
        let last: usize = last.parse().unwrap();
        assert_eq!(last, content.len() - 1);
        if first > 0 {
            assert!(request.contains(&format!("if-range: \"sha256:{digest}\"")));
        }
        (
            206,
            vec![
                ("Content-Type".into(), "application/octet-stream".into()),
                ("Accept-Ranges".into(), "bytes".into()),
                ("ETag".into(), format!("\"sha256:{digest}\"")),
                ("X-Content-SHA256".into(), digest.clone()),
                (
                    "Content-Range".into(),
                    format!("bytes {first}-{last}/{}", content.len()),
                ),
            ],
            content[first..=last].into(),
        )
    }))
}
fn source() -> Download {
    Download::EntityFile {
        file: "file".into(),
        version: "version-one".into(),
    }
}

#[tokio::test]
async fn download_without_required_content_length_never_writes_or_finishes() {
    let content = "b".repeat(CHUNK_BYTES as usize);
    let expected = format!("{:x}", Sha256::digest(content.as_bytes()));
    let server = Server::new(Box::new(move |request| {
        if request.starts_with("GET /api/v1/capabilities ") {
            return (200, vec![], enabled());
        }
        assert!(request.starts_with("GET /api/v1/entity-files/file/content?version=version-one "));
        let mut encoded = String::new();
        for chunk in content.as_bytes().chunks(65_521) {
            encoded.push_str(&format!("{:x}\r\n", chunk.len()));
            encoded.push_str(std::str::from_utf8(chunk).unwrap());
            encoded.push_str("\r\n");
        }
        encoded.push_str("0\r\n\r\n");
        (
            206,
            vec![
                ("Transfer-Encoding".into(), "chunked".into()),
                ("Content-Type".into(), "application/octet-stream".into()),
                ("Accept-Ranges".into(), "bytes".into()),
                ("ETag".into(), format!("\"sha256:{expected}\"")),
                ("X-Content-SHA256".into(), expected.clone()),
                (
                    "Content-Range".into(),
                    format!("bytes 0-{}/{CHUNK_BYTES}", CHUNK_BYTES - 1),
                ),
            ],
            encoded,
        )
    }));
    let client = client(&server).await;
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("chunked download");
    let selected = client.approve_destination(path.clone()).await.unwrap();
    let result = client
        .download_step(
            selected.handle.clone(),
            source(),
            CHUNK_BYTES.to_string(),
            "0".into(),
        )
        .await;
    assert!(matches!(result, Err(Error::InvalidResponse)));
    assert_eq!(std::fs::metadata(&path).unwrap().len(), 0);
    client.discard_selection(&selected.handle).unwrap();
    assert!(!path.exists());
}

#[tokio::test]
async fn paused_uploads_can_restart_with_bounded_native_chunks_without_publication() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("source ü.bin");
    let content = "a".repeat(CHUNK_BYTES as usize) + "tail";
    let size = content.len() as u64;
    std::fs::write(&path, &content).unwrap();
    let puts = Arc::new(AtomicU64::new(0));
    let observed = puts.clone();
    let server = Server::new(Box::new(move |request| {
        if request.starts_with("GET /api/v1/capabilities ") {
            return (200, vec![], enabled());
        }
        if request.starts_with("GET /api/v1/transfers/transfer ") {
            return (
                200,
                vec![("ETag".into(), "\"manifest:1\"".into())],
                manifest(size, 0),
            );
        }
        if request.starts_with("GET /api/v1/transfers/transfer/chunks?") {
            return (
                200,
                vec![],
                json!({"items":[],"page":{"has_more":false,"next_cursor":null}}).to_string(),
            );
        }
        assert!(request.starts_with("PUT /api/v1/transfers/transfer/chunks/"));
        let body = request.split_once("\r\n\r\n").unwrap().1;
        assert!(body.len() as u64 <= CHUNK_BYTES);
        assert!(request.contains(&format!(
            "x-chunk-sha256: {:x}",
            Sha256::digest(body.as_bytes())
        )));
        observed.fetch_add(1, Ordering::SeqCst);
        (204, vec![], String::new())
    }));
    let client = client(&server).await;
    let files = client.approve_files(vec![path], false).await.unwrap();
    let handles = vec![files[0].handle.clone()];
    let paused = client
        .begin_upload("transfer".into(), handles.clone())
        .unwrap();
    client.jobs.cancel(&paused).unwrap();
    assert_eq!(wait(&client, &paused).await.state, "cancelled");
    assert_eq!(puts.load(Ordering::SeqCst), 0);
    client.jobs.forget(&paused).unwrap();
    let job = client.begin_upload("transfer".into(), handles).unwrap();
    let state = wait(&client, &job).await;
    assert_eq!(state.state, "completed", "{:?}", state.error);
    assert_eq!(state.peak_payload_buffer_bytes, CHUNK_BYTES.to_string());
    assert_eq!(puts.load(Ordering::SeqCst), 2);
    assert_eq!(
        state.result.unwrap().file_checksums[0].sha256,
        format!("{:x}", Sha256::digest(content.as_bytes()))
    );
    assert!(
        !server
            .requests
            .lock()
            .unwrap()
            .iter()
            .any(|r| r.contains("/finalize"))
    );
}
#[tokio::test]
async fn native_download_resumes_native_ranges_checks_whole_digest_and_rejects_rebinding() {
    let content = "a".repeat(CHUNK_BYTES as usize) + "tail";
    let total = content.len().to_string();
    let server = download_server(content.clone(), false);
    let client = client(&server).await;
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("download ü.bin");
    let selected = client.approve_destination(path.clone()).await.unwrap();
    let first = client
        .download_step(selected.handle.clone(), source(), total.clone(), "0".into())
        .await
        .unwrap();
    assert!(!first.finished);
    assert_eq!(first.offset, CHUNK_BYTES.to_string());
    assert_eq!(first.payload_buffer_bytes, CHUNK_BYTES.to_string());
    assert!(
        client
            .finish_download(selected.handle.clone())
            .await
            .is_err()
    );
    let mut other = source();
    if let Download::EntityFile { version, .. } = &mut other {
        *version = "different".into();
    }
    assert!(matches!(
        client
            .download_step(
                selected.handle.clone(),
                other,
                total.clone(),
                first.offset.clone()
            )
            .await,
        Err(Error::Forbidden)
    ));
    let last = client
        .download_step(selected.handle.clone(), source(), total, first.offset)
        .await
        .unwrap();
    assert!(last.finished);
    assert_eq!(last.payload_buffer_bytes, "4");
    assert!(serde_json::to_string(&last).unwrap().len() < 200);
    assert_eq!(
        server.requests.lock().unwrap().len(),
        2,
        "one capability request and one download stream"
    );
    client.finish_download(selected.handle).await.unwrap();
    assert_eq!(std::fs::read(path).unwrap(), content.as_bytes());
}
#[tokio::test]
async fn incorrect_download_digest_never_finishes_and_cancellation_removes_owned_partial() {
    let server = download_server("contents".into(), true);
    let client = client(&server).await;
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("download");
    let selected = client.approve_destination(path.clone()).await.unwrap();
    client
        .download_step(selected.handle.clone(), source(), "8".into(), "0".into())
        .await
        .unwrap();
    assert!(matches!(
        client.finish_download(selected.handle.clone()).await,
        Err(Error::InvalidResponse)
    ));
    client.discard_selection(&selected.handle).unwrap();
    assert!(!path.exists());
    let selected = client.approve_destination(path.clone()).await.unwrap();
    client.deactivate();
    assert!(!path.exists());
    assert!(
        client
            .download_step(selected.handle, source(), "8".into(), "0".into())
            .await
            .is_err()
    );
}
