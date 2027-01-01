use super::*;
use openmis_ui::transport::{HttpBytesRequest, HttpBytesResponse, transfers::Download};
use serde_json::json;
struct BytesFixture {
    requests: Mutex<Vec<HttpBytesRequest>>,
    responses: Mutex<VecDeque<HttpBytesResponse>>,
}
impl Transport for BytesFixture {
    fn send(&self, _: HttpRequest) -> Pin<Box<dyn Future<Output = Result<HttpResponse, UiError>>>> {
        Box::pin(async {
            Ok(HttpResponse { status: 200, headers: BTreeMap::from([("x-csrf-token".into(), "session-csrf".into())]), body: json!({"id":"session","mode":"cookie","identity":{"id":"actor","revision":"1","active":true,"user_name":"actor","display_name":"Actor"},"expires_at":"2026-12-30T00:00:00Z"}).to_string() })
        })
    }
    fn send_bytes(
        &self,
        request: HttpBytesRequest,
    ) -> Pin<Box<dyn Future<Output = Result<HttpBytesResponse, UiError>>>> {
        self.requests.lock().unwrap().push(request);
        let response = self.responses.lock().unwrap().pop_front().unwrap();
        Box::pin(async move { Ok(response) })
    }
}
fn bytes_client(responses: Vec<HttpBytesResponse>) -> (Client, Arc<BytesFixture>) {
    let fixture = Arc::new(BytesFixture {
        requests: Mutex::new(vec![]),
        responses: Mutex::new(responses.into()),
    });
    (
        Client::new(endpoint("/relocated/api/v1/"), fixture.clone()),
        fixture,
    )
}
fn partial() -> HttpBytesResponse {
    let sha = "a".repeat(64);
    HttpBytesResponse {
        status: 206,
        headers: BTreeMap::from([
            ("content-type".into(), "application/octet-stream".into()),
            ("accept-ranges".into(), "bytes".into()),
            ("content-length".into(), "3".into()),
            ("content-range".into(), "bytes 0-2/3".into()),
            ("etag".into(), format!("\"sha256:{sha}\"")),
            ("x-content-sha256".into(), sha),
        ]),
        body: vec![1, 2, 3],
    }
}
#[test]
fn download_accepts_proxy_parameters_only_on_the_expected_media_type() {
    use openmis_ui::transport::transfers::validate_download_reply;
    for (content_type, accepted) in [
        ("application/octet-stream; charset=utf-8", true),
        ("Application/Octet-Stream ; charset=UTF-8", true),
        ("text/plain; charset=utf-8", false),
        ("application/octet-stream-extra", false),
        ("application/octet-stream; charset=UTF-8, text/html", false),
    ] {
        let mut reply = partial();
        reply
            .headers
            .insert("content-type".into(), content_type.into());
        assert_eq!(
            validate_download_reply(reply, 3, 0, None).is_ok(),
            accepted,
            "{content_type}"
        );
    }
}

#[tokio::test]
async fn bounded_upload_uses_session_and_digest_without_forbidden_fetch_headers() {
    let (client, fixture) = bytes_client(vec![HttpBytesResponse {
        status: 204,
        headers: BTreeMap::new(),
        body: vec![],
    }]);
    client.get_session().await.unwrap();
    client
        .put_transfer_chunk("transfer/ü", 1280, &"a".repeat(64), vec![1, 2, 3])
        .await
        .unwrap();
    assert!(
        client
            .put_transfer_chunk("id", 0, &"a".repeat(64), vec![])
            .await
            .is_err()
    );
    assert!(
        client
            .put_transfer_chunk("id", 0, "bad", vec![1])
            .await
            .is_err()
    );
    let requests = fixture.requests.lock().unwrap();
    assert_eq!(requests.len(), 1);
    let r = &requests[0];
    assert!(r.url.ends_with("/transfers/transfer%2F%C3%BC/chunks/1280"));
    assert_eq!(r.method, "PUT");
    assert_eq!(r.headers["x-csrf-token"], "session-csrf");
    assert_eq!(r.headers["content-type"], "application/octet-stream");
    assert_eq!(r.headers["x-chunk-sha256"], "a".repeat(64));
    for key in [
        "content-length",
        "transfer-encoding",
        "content-encoding",
        "idempotency-key",
        "if-match",
        "authorization",
    ] {
        assert!(!r.headers.contains_key(key));
    }
    assert_eq!(r.body.as_ref().unwrap(), &[1, 2, 3]);
}
#[tokio::test]
async fn download_pins_native_version_and_rejects_wrong_ranges_representations_and_lengths() {
    let mut wrong_range = partial();
    wrong_range
        .headers
        .insert("content-range".into(), "bytes 1-3/4".into());
    let mut wrong_status = partial();
    wrong_status.status = 200;
    let mut short = partial();
    short.body.pop();
    let mut changed = partial();
    changed
        .headers
        .insert("etag".into(), format!("\"sha256:{}\"", "b".repeat(64)));
    let (client, fixture) =
        bytes_client(vec![partial(), wrong_range, wrong_status, short, changed]);
    let source = Download::EntityFile {
        file: "file/ü".into(),
        version: "native:old/one".into(),
    };
    let first = client.download_range(&source, 3, 0, None).await.unwrap();
    assert_eq!(first.bytes, [1, 2, 3]);
    for _ in 0..4 {
        assert!(
            client
                .download_range(&source, 3, 0, Some(&first.sha256))
                .await
                .is_err()
        );
    }
    let requests = fixture.requests.lock().unwrap();
    let url = url::Url::parse(&requests[0].url).unwrap();
    assert_eq!(
        url.path(),
        "/relocated/api/v1/entity-files/file%2F%C3%BC/content"
    );
    assert_eq!(
        url.query_pairs().next().unwrap(),
        ("version".into(), "native:old/one".into())
    );
    assert_eq!(requests[0].headers["range"], "bytes=0-2");
    assert_eq!(
        requests[1].headers["if-range"],
        format!("\"sha256:{}\"", first.sha256)
    );
}
#[tokio::test]
async fn transfer_controls_retain_exact_preconditions_and_cancel_has_no_body() {
    let fixture = Arc::new(Fixture { requests: Mutex::new(vec![]), responses: Mutex::new((0..2).map(|_| HttpResponse { status: 202, headers: BTreeMap::new(), body: json!({"id":"op","revision":"op:1","operation_id":"finalize_transfer","state":"queued","accepted_at":"2026-12-29T10:00:00Z","updated_at":"2026-12-29T10:00:00Z","cancellable":true}).to_string() }).collect()) });
    let client = Client::new(endpoint("/relocated/api/v1/"), fixture.clone());
    let input = dto::FinalizeTransferRequest {
        manifest_revision: dto::Revision("manifest:1".into()),
        file_checksums: vec![dto::FinalizeTransferRequestFileChecksumsItem {
            file_key: "file-0".into(),
            sha256: "a".repeat(64),
        }],
    };
    client
        .finalize_transfer("id", "stable-finalize-key", &input)
        .await
        .unwrap();
    client
        .cancel_transfer("id", "stable-cancel-key", "manifest:1")
        .await
        .unwrap();
    let requests = fixture.requests.lock().unwrap();
    assert_eq!(requests[0].headers["if-match"], "\"manifest:1\"");
    assert_eq!(
        requests[0].headers["idempotency-key"],
        "stable-finalize-key"
    );
    assert_eq!(requests[0].response_budget.max_bytes(), 16 * 1024 * 1024);
    assert_eq!(requests[1].method, "DELETE");
    assert!(requests[1].body.is_none());
}
