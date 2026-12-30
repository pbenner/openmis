use super::*;

#[tokio::test]
async fn overlapping_steps_do_not_share_offsets_or_duplicate_writes() {
    let content = "a".repeat(CHUNK_BYTES as usize) + "tail";
    let total = content.len().to_string();
    let server = download_server(content, false);
    let client = client(&server).await;
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("overlap");
    let selected = client.approve_destination(path.clone()).await.unwrap();
    let (a, b) = tokio::join!(
        client.download_step(selected.handle.clone(), source(), total.clone(), "0".into()),
        client.download_step(selected.handle.clone(), source(), total, "0".into())
    );
    assert!(matches!(
        (&a, &b),
        (Ok(_), Err(Error::Capacity)) | (Err(Error::Capacity), Ok(_))
    ));
    assert_eq!(std::fs::metadata(&path).unwrap().len(), CHUNK_BYTES);
    assert_eq!(server.requests.lock().unwrap().len(), 2);
    client.discard_selection(&selected.handle).unwrap();
    assert!(!path.exists());
}

#[tokio::test]
async fn session_invalidation_rejects_the_retained_response_before_another_write() {
    let content = "a".repeat(CHUNK_BYTES as usize) + "tail";
    let total = content.len().to_string();
    let server = download_server(content, false);
    let client = client(&server).await;
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("expired");
    let selected = client.approve_destination(path.clone()).await.unwrap();
    client
        .download_step(selected.handle.clone(), source(), total.clone(), "0".into())
        .await
        .unwrap();
    assert!(matches!(
        client
            .request(server.request("GET", "auth/session", None))
            .await,
        Err(Error::SessionExpired)
    ));
    assert!(matches!(
        client
            .download_step(
                selected.handle.clone(),
                source(),
                total,
                CHUNK_BYTES.to_string()
            )
            .await,
        Err(Error::SessionExpired)
    ));
    assert_eq!(std::fs::metadata(&path).unwrap().len(), CHUNK_BYTES);
    client.discard_selection(&selected.handle).unwrap();
    assert!(!path.exists());
}

#[tokio::test]
async fn pause_releases_stream_and_resumes_at_the_confirmed_offset() {
    let content = "a".repeat(CHUNK_BYTES as usize) + "tail";
    let total = content.len().to_string();
    let server = download_server(content.clone(), false);
    let client = client(&server).await;
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("paused ü.bin");
    let selected = client.approve_destination(path.clone()).await.unwrap();
    let first = client
        .download_step(selected.handle.clone(), source(), total.clone(), "0".into())
        .await
        .unwrap();
    client.pause_download(&selected.handle).unwrap();
    client.pause_download(&selected.handle).unwrap();
    let last = client
        .download_step(selected.handle.clone(), source(), total, first.offset)
        .await
        .unwrap();
    assert!(last.finished);
    client.finish_download(selected.handle).await.unwrap();
    assert_eq!(std::fs::read(path).unwrap(), content.as_bytes());
    let requests = server.requests.lock().unwrap();
    assert_eq!(requests.len(), 3);
    assert!(requests[2].contains(&format!(
        "range: bytes={}-{}",
        CHUNK_BYTES,
        content.len() - 1
    )));
    assert!(requests[2].contains("if-range: \"sha256:"));
}

#[tokio::test]
async fn retained_streams_obey_request_capacity_and_discard_releases_the_permit() {
    let content = "a".repeat(CHUNK_BYTES as usize) + "tail";
    let total = content.len().to_string();
    let server = download_server(content, false);
    let client = client(&server).await;
    let root = tempfile::tempdir().unwrap();
    let mut handles = Vec::new();
    for i in 0..9 {
        let selected = client
            .approve_destination(root.path().join(format!("file-{i}")))
            .await
            .unwrap();
        let result = client
            .download_step(selected.handle.clone(), source(), total.clone(), "0".into())
            .await;
        if i < 8 {
            assert!(result.is_ok());
        } else {
            assert!(matches!(result, Err(Error::Capacity)));
        }
        handles.push(selected.handle);
    }
    client.discard_selection(&handles[0]).unwrap();
    assert!(
        client
            .download_step(handles[8].clone(), source(), total, "0".into())
            .await
            .is_ok()
    );
    client.deactivate();
    assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 0);
}

#[tokio::test]
async fn truncated_stream_retries_only_the_last_unwritten_range() {
    let content = "a".repeat(CHUNK_BYTES as usize) + "tail";
    let size = content.len();
    let digest = format!("{:x}", Sha256::digest(content.as_bytes()));
    let server = Server::new(Box::new(move |request| {
        if request.starts_with("GET /api/v1/capabilities ") {
            return (200, vec![], enabled());
        }
        let resumed = request.contains(&format!("range: bytes={CHUNK_BYTES}-"));
        let offset = if resumed { CHUNK_BYTES as usize } else { 0 };
        (
            206,
            vec![
                ("Content-Type".into(), "application/octet-stream".into()),
                ("Accept-Ranges".into(), "bytes".into()),
                ("ETag".into(), format!("\"sha256:{digest}\"")),
                ("X-Content-SHA256".into(), digest.clone()),
                ("Content-Length".into(), (size - offset).to_string()),
                (
                    "Content-Range".into(),
                    format!("bytes {offset}-{}/{}", size - 1, size),
                ),
            ],
            if resumed {
                "tail".into()
            } else {
                content[..CHUNK_BYTES as usize].into()
            },
        )
    }));
    let client = client(&server).await;
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("retry");
    let selected = client.approve_destination(path.clone()).await.unwrap();
    client
        .download_step(
            selected.handle.clone(),
            source(),
            size.to_string(),
            "0".into(),
        )
        .await
        .unwrap();
    let failed = client
        .download_step(
            selected.handle.clone(),
            source(),
            size.to_string(),
            CHUNK_BYTES.to_string(),
        )
        .await;
    assert!(matches!(
        failed,
        Err(Error::Network | Error::InvalidResponse)
    ));
    assert_eq!(std::fs::metadata(&path).unwrap().len(), CHUNK_BYTES);
    assert!(
        client
            .finish_download(selected.handle.clone())
            .await
            .is_err()
    );
    let last = client
        .download_step(
            selected.handle.clone(),
            source(),
            size.to_string(),
            CHUNK_BYTES.to_string(),
        )
        .await
        .unwrap();
    assert!(last.finished);
    client.finish_download(selected.handle).await.unwrap();
    assert_eq!(std::fs::metadata(path).unwrap().len(), size as u64);
    assert_eq!(server.requests.lock().unwrap().len(), 3);
}
