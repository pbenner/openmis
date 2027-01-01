//! SDK transport contracts use a local HTTP peer; native parity remains T139.
use axum::{
    Router,
    body::{Body, to_bytes},
    extract::{Request, State},
    http::{Response, StatusCode},
};
use openmis_client::{Client, ClientOptions, ConditionalMutationOptions, Error};
use openmis_contracts::{Wire, dto::EntityKind, dto::UpdateEntityRequest};
use serde_json::{Value, json};
use std::{
    collections::{BTreeSet, VecDeque},
    sync::{Arc, Mutex},
    time::Duration,
};

#[path = "rust_sdk_methods.rs"]
mod methods;

#[derive(Clone, Debug)]
struct Observed {
    method: String,
    path: String,
    headers: axum::http::HeaderMap,
    body: Vec<u8>,
}

#[derive(Clone, Default)]
struct Peer {
    seen: Arc<Mutex<Vec<Observed>>>,
    responses: Arc<Mutex<VecDeque<(u16, Value)>>>,
    capabilities: Arc<Mutex<Value>>,
}

impl Peer {
    async fn start(responses: Vec<(u16, Value)>) -> (Self, String, tokio::task::JoinHandle<()>) {
        let state = Self {
            responses: Arc::new(Mutex::new(responses.into())),
            capabilities: Arc::new(Mutex::new(capabilities())),
            ..Self::default()
        };
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}/api/v1/", listener.local_addr().unwrap());
        let app = Router::new().fallback(reply).with_state(state.clone());
        let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (state, endpoint, task)
    }
}

fn capabilities() -> Value {
    json!({"api_version":"1","server_version":"fixture","installation_id":"fixture",
        "active_family":"openmis","write_mode":"enabled","epoch":"1",
        "entity_kinds":["objects"],"property_kinds":["integer","text"],
        "operations":methods::names(),"features":[],"search_index_state":"ready",
        "model_revision":"model-1","max_page_size":200,"transfer_chunk_bytes":8388608})
}

async fn reply(State(peer): State<Peer>, request: Request) -> Response<Body> {
    if request.uri().path() == "/api/v1/capabilities" {
        return Response::builder()
            .header("content-type", "application/json")
            .body(Body::from(peer.capabilities.lock().unwrap().to_string()))
            .unwrap();
    }
    let (parts, body) = request.into_parts();
    let bytes = to_bytes(body, 1024 * 1024).await.unwrap().to_vec();
    peer.seen.lock().unwrap().push(Observed {
        method: parts.method.to_string(),
        path: parts.uri.to_string(),
        headers: parts.headers,
        body: bytes,
    });
    let (status, body) = peer
        .responses
        .lock()
        .unwrap()
        .pop_front()
        .unwrap_or((500, problem(500, false)));
    Response::builder()
        .status(StatusCode::from_u16(status).unwrap())
        .header(
            "content-type",
            if status >= 400 {
                "application/problem+json"
            } else {
                "application/json"
            },
        )
        .body(Body::from(body.to_string()))
        .unwrap()
}

fn options() -> ClientOptions {
    ClientOptions {
        allow_loopback_http: true,
        max_retries: 0,
        retry_delay: Duration::ZERO,
        ..ClientOptions::default()
    }
}

fn problem(status: u16, retryable: bool) -> Value {
    json!({"type":"https://example.invalid/problem","title":"Request rejected","status":status,
        "detail":"Fixture rejection","code":"fixture_problem","trace_id":"trace-1",
        "field_errors":[{"path":"/properties/SCORE","code":"invalid","message":"Use a valid value"}],
        "operation_id":"operation-1","retryable":retryable})
}

fn accepted() -> Value {
    json!({"id":"operation-1","revision":"revision-1","operation_id":"update_entity","state":"accepted",
        "accepted_at":"2026-12-30T00:00:00Z","updated_at":"2026-12-30T00:00:00Z","cancellable":true})
}

#[test]
fn every_public_operation_has_async_and_opt_in_blocking_methods() {
    let contract: Value = serde_json::from_str(include_str!(
        "../../specs/001-openmis-foundation/contracts/openapi.json"
    ))
    .unwrap();
    let expected: BTreeSet<_> = contract["paths"]
        .as_object()
        .unwrap()
        .values()
        .flat_map(|item| item.as_object().unwrap().values())
        .filter_map(|operation| operation["operationId"].as_str())
        .collect();
    let actual: BTreeSet<_> = methods::names().into_iter().collect();
    assert_eq!(actual, expected);
    assert_eq!(actual.len(), 96);
    methods::assert_async();
    #[cfg(feature = "blocking")]
    methods::assert_blocking();
}

#[tokio::test]
async fn lost_mutation_response_keeps_key_body_and_precondition_on_bounded_retry() {
    let (peer, endpoint, task) =
        Peer::start(vec![(503, problem(503, true)), (202, accepted())]).await;
    let client = Client::new(
        &endpoint,
        ClientOptions {
            max_retries: 1,
            ..options()
        },
    )
    .unwrap();
    let input = UpdateEntityRequest::from_json(r#"{"description":null,"properties":{"SCORE":{"kind":"integer","value":"9007199254740993"},"NOTES":{"kind":"text","value":""}}}"#).unwrap();
    let result = client
        .update_entity(
            EntityKind::Objects,
            "record/with?unicode=測定",
            &input,
            &ConditionalMutationOptions {
                idempotency_key: "retained-key-0001".into(),
                if_match: "\"revision-1\"".into(),
            },
        )
        .await
        .unwrap();
    assert_eq!(result.id.0, "operation-1");
    let seen = peer.seen.lock().unwrap();
    assert_eq!(seen.len(), 2);
    assert_eq!(seen[0].method, "PATCH");
    assert_eq!(
        seen[0].path,
        "/api/v1/entities/objects/record%2Fwith%3Funicode%3D%E6%B8%AC%E5%AE%9A"
    );
    assert_eq!(seen[0].path, seen[1].path);
    assert_eq!(seen[0].body, seen[1].body);
    assert_eq!(
        serde_json::from_slice::<Value>(&seen[0].body).unwrap(),
        serde_json::from_str::<Value>(&input.to_json().unwrap()).unwrap()
    );
    for request in &*seen {
        assert_eq!(request.headers["idempotency-key"], "retained-key-0001");
        assert_eq!(request.headers["if-match"], "\"revision-1\"");
    }
    task.abort();
}

#[tokio::test]
async fn declared_problem_statuses_retain_structured_details_without_retrying_denials() {
    let contract: Value = serde_json::from_str(include_str!(
        "../../specs/001-openmis-foundation/contracts/openapi.json"
    ))
    .unwrap();
    let mut statuses: BTreeSet<u16> = contract["paths"]
        .as_object()
        .unwrap()
        .values()
        .flat_map(|p| p.as_object().unwrap().values())
        .filter_map(|o| o["responses"].as_object())
        .flat_map(|r| r.keys())
        .filter_map(|s| s.parse().ok())
        .filter(|s| *s >= 400)
        .collect();
    // The catalog uses a default Problem response with a 400..599 status range.
    let status_schema = &contract["components"]["schemas"]["Problem"]["properties"]["status"];
    statuses.extend(
        status_schema["minimum"].as_u64().unwrap() as u16
            ..=status_schema["maximum"].as_u64().unwrap() as u16,
    );
    assert!(!statuses.is_empty());
    for status in statuses {
        let (peer, endpoint, task) = Peer::start(vec![(status, problem(status, false))]).await;
        let client = Client::new(
            &endpoint,
            ClientOptions {
                max_retries: 2,
                ..options()
            },
        )
        .unwrap();
        let error = client
            .get_entity(EntityKind::Objects, "record-1")
            .await
            .unwrap_err();
        match error {
            Error::Problem(value) => {
                assert_eq!(value.status.as_u64(), Some(u64::from(status)));
                assert_eq!(value.code, "fixture_problem");
                assert_eq!(value.trace_id, "trace-1");
                assert_eq!(value.field_errors.len(), 1);
            }
            other => panic!("Lost typed problem: {other}"),
        }
        assert_eq!(peer.seen.lock().unwrap().len(), 1);
        task.abort();
    }
}

#[tokio::test]
async fn retry_budget_and_endpoint_settings_are_owned_by_each_client() {
    let (first, a, task_a) = Peer::start(vec![(503, problem(503, true)); 3]).await;
    let (second, b, task_b) =
        Peer::start(vec![(200, json!({"status":"ok","version":"second"}))]).await;
    let one = Client::new(
        &a,
        ClientOptions {
            max_retries: 2,
            ..options()
        },
    )
    .unwrap();
    let two = Client::new(&b, options()).unwrap();
    assert!(one.get_health().await.is_err());
    assert_eq!(two.get_health().await.unwrap().version, "second");
    assert_eq!(first.seen.lock().unwrap().len(), 3);
    assert_eq!(second.seen.lock().unwrap().len(), 1);
    task_a.abort();
    task_b.abort();
}

#[tokio::test]
async fn pruned_receipts_remain_receipts_and_unknown_required_variants_are_errors() {
    let mut pruned = accepted();
    pruned["state"] = json!("completed");
    pruned["result_pruned"] = json!(true);
    pruned["result_identity"] = json!({"kind":"entity","id":"stable-result"});
    let mut unknown = accepted();
    unknown["state"] = json!("future-state");
    let (peer, endpoint, task) = Peer::start(vec![(200, pruned), (200, unknown)]).await;
    let client = Client::new(&endpoint, options()).unwrap();
    let result = client.get_operation("operation-1").await.unwrap();
    assert_eq!(
        serde_json::to_value(result).unwrap()["result_identity"]["id"],
        "stable-result"
    );
    assert!(matches!(
        client.get_operation("operation-1").await,
        Err(Error::UnsupportedVariant { .. })
    ));
    assert_eq!(peer.seen.lock().unwrap().len(), 2);
    task.abort();
}

#[test]
fn endpoint_validation_does_not_guess_hosts_or_accept_credentials() {
    for endpoint in [
        "relative",
        "https://user:secret@example.invalid/api/v1/",
        "https://example.invalid/api/v1/?secret=x",
        "http://remote.example.invalid/api/v1/",
    ] {
        let error = Client::new(endpoint, options())
            .err()
            .expect("Invalid endpoint accepted");
        assert!(!error.to_string().contains("secret"));
    }
}

#[tokio::test]
async fn a_truncated_response_body_retries_within_the_same_request_budget() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}/api/v1/", listener.local_addr().unwrap());
    let task = tokio::spawn(async move {
        for attempt in 0..2 {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = vec![0; 4096];
            let length = socket.read(&mut request).await.unwrap();
            assert!(String::from_utf8_lossy(&request[..length]).starts_with("GET /api/v1/health "));
            let body = r#"{"status":"ok","version":"recovered"}"#;
            socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",body.len()).as_bytes()).await.unwrap();
            if attempt == 0 {
                socket.write_all(&body.as_bytes()[..5]).await.unwrap();
                tokio::time::sleep(Duration::from_millis(20)).await;
            } else {
                socket.write_all(body.as_bytes()).await.unwrap();
            }
            socket.shutdown().await.unwrap();
        }
    });
    let client = Client::new(
        &endpoint,
        ClientOptions {
            max_retries: 1,
            ..options()
        },
    )
    .unwrap();
    let result = client.get_health().await;
    if result.is_err() {
        task.abort();
    }
    assert_eq!(result.unwrap().version, "recovered");
    task.await.unwrap();
}

#[tokio::test]
async fn rejected_renegotiation_discards_previously_advertised_operations() {
    let (peer, endpoint, task) = Peer::start(vec![]).await;
    let client = Client::new(&endpoint, options()).unwrap();
    client.negotiate().await.unwrap();
    peer.capabilities.lock().unwrap()["api_version"] = json!("999");
    assert!(matches!(
        client.get_capabilities().await,
        Err(Error::UnsupportedVersion)
    ));
    assert!(matches!(
        client.get_entity(EntityKind::Objects, "record-1").await,
        Err(Error::UnsupportedVersion)
    ));
    assert!(peer.seen.lock().unwrap().is_empty());
    task.abort();
}

#[tokio::test]
async fn transport_timeout_is_typed_and_does_not_send_a_cancel_request() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}/api/v1/", listener.local_addr().unwrap());
    let requests = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let observed = Arc::clone(&requests);
    let app = Router::new().fallback(move || {
        let observed = Arc::clone(&observed);
        async move {
            observed.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            tokio::time::sleep(Duration::from_secs(2)).await;
            axum::Json(json!({"status":"ok","version":"slow"}))
        }
    });
    let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let client = Client::new(
        &endpoint,
        ClientOptions {
            timeout: Duration::from_millis(50),
            ..options()
        },
    )
    .unwrap();
    assert!(matches!(
        client.get_health().await,
        Err(Error::Timeout { .. })
    ));
    assert_eq!(requests.load(std::sync::atomic::Ordering::SeqCst), 1);
    task.abort();
}

#[cfg(feature = "blocking")]
#[tokio::test]
async fn blocking_client_works_on_ordinary_threads_and_rejects_runtime_threads() {
    assert!(
        openmis_client::blocking::Client::new("https://example.invalid/api/v1/", options())
            .is_err()
    );
    let (peer, endpoint, task) =
        Peer::start(vec![(200, json!({"status":"ok","version":"blocking"}))]).await;
    let result = tokio::task::spawn_blocking(move || {
        std::thread::spawn(move || {
            openmis_client::blocking::Client::new(&endpoint, options())
                .unwrap()
                .get_health()
        })
        .join()
        .unwrap()
    })
    .await
    .unwrap()
    .unwrap();
    assert_eq!(result.version, "blocking");
    assert_eq!(peer.seen.lock().unwrap().len(), 1);
    task.abort();
}

#[cfg(feature = "blocking")]
#[tokio::test]
async fn owned_blocking_range_reader_survives_client_drop() {
    use std::io::Read;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}/api/v1/", listener.local_addr().unwrap());
    let app = Router::new().fallback(|request: Request| async move {
        if request.uri().path() == "/api/v1/capabilities" {
            return Response::builder()
                .header("content-type", "Application/JSON ; charset=utf-8")
                .body(Body::from(capabilities().to_string()))
                .unwrap();
        }
        assert_eq!(request.headers()["range"], "bytes=3-5");
        Response::builder()
            .status(206)
            .header("content-type", "Application/Octet-Stream ; charset=UTF-8")
            .header("content-range", "bytes 3-5/9")
            .header("content-length", "3")
            .body(Body::from("def"))
            .unwrap()
    });
    let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    tokio::task::spawn_blocking(move || {
        std::thread::spawn(move || {
            let client = openmis_client::blocking::Client::new(&endpoint, options()).unwrap();
            let mut reader = client
                .download_dataset_file(
                    "dataset",
                    "file",
                    Some(openmis_client::ByteRange {
                        start: 3,
                        end_inclusive: Some(5),
                    }),
                )
                .unwrap();
            drop(client);
            assert_eq!(reader.length(), 3);
            let mut bytes = Vec::new();
            reader.read_to_end(&mut bytes).unwrap();
            assert_eq!(bytes, b"def");
        })
        .join()
        .unwrap()
    })
    .await
    .unwrap();
    task.abort();
}

#[tokio::test]
async fn malformed_ranges_and_wrong_upload_lengths_fail_before_consumption() {
    let (peer, endpoint, task) = Peer::start(vec![]).await;
    let client = Client::new(&endpoint, options()).unwrap();
    assert!(matches!(
        client
            .download_dataset_file(
                "dataset",
                "file",
                Some(openmis_client::ByteRange {
                    start: 5,
                    end_inclusive: Some(3)
                })
            )
            .await,
        Err(Error::InvalidRange)
    ));
    let input = Box::pin(std::io::Cursor::new(vec![1, 2, 3]));
    assert!(matches!(
        client
            .put_transfer_chunk("transfer", "0", input, 2, &"0".repeat(64))
            .await,
        Err(Error::InvalidChunk)
    ));
    assert!(peer.seen.lock().unwrap().is_empty());
    task.abort();
}

#[tokio::test]
async fn completing_a_multi_step_login_preserves_a_continuing_challenge() {
    let corpus: Value = serde_json::from_str(include_str!("wire-cases.json")).unwrap();
    let challenge = corpus
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["name"] == "api_LoginChallenge")
        .unwrap()["value"]
        .clone();
    let request = corpus
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["name"] == "api_CompleteSessionRequest")
        .unwrap()["value"]
        .clone();
    let (peer, endpoint, task) = Peer::start(vec![(200, challenge.clone())]).await;
    let client = Client::new(&endpoint, options()).unwrap();
    let result = client
        .complete_session(
            &openmis_client::dto::CompleteSessionRequest::from_json(&request.to_string()).unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(serde_json::to_value(result).unwrap(), challenge);
    assert_eq!(peer.seen.lock().unwrap().len(), 1);
    task.abort();
}

#[tokio::test]
async fn helper_wait_preserves_pruned_identity_and_timeout_never_cancels() {
    let (peer, endpoint, task) = Peer::start(vec![(200, json!({
        "id":"operation-1","revision":"revision-1","operation_id":"update_entity","state":"completed",
        "accepted_at":"2026-12-30T00:00:00Z","updated_at":"2026-12-30T00:00:00Z","cancellable":false,
        "result_pruned":true,"result_identity":{"kind":"entity","id":"stable-result"}
    })), (200, accepted())]).await;
    let client = Client::new(&endpoint, options()).unwrap();
    let wait = openmis_client::helpers::WaitOptions {
        // Pruned-identity decoding is independent of the later deadline case.
        timeout: Duration::from_secs(5),
        poll_interval: Duration::from_secs(1),
    };
    match client
        .wait_operation("operation-1", &wait)
        .await
        .unwrap_err()
    {
        Error::ResultPruned(identity) => assert_eq!(identity.id.0, "stable-result"),
        error => panic!("Wrong error: {error}"),
    }
    let short_wait = openmis_client::helpers::WaitOptions {
        timeout: Duration::from_millis(20),
        ..wait
    };
    assert!(matches!(
        client.wait_operation("operation-1", &short_wait).await,
        Err(Error::Timeout { .. })
    ));
    assert!(
        peer.seen
            .lock()
            .unwrap()
            .iter()
            .all(|request| request.method == "GET")
    );
    task.abort();
}

#[tokio::test]
async fn helper_pagination_is_lazy_and_rejects_repeated_cursor() {
    use openmis_client::helpers::{Pager, PaginationOptions};
    let seen = Arc::new(Mutex::new(Vec::new()));
    let observed = Arc::clone(&seen);
    let mut pager = Pager::new(PaginationOptions {page_size:1,max_pages:3}, move |cursor, limit| {
        observed.lock().unwrap().push((cursor,limit));
        async { Ok(openmis_client::dto::GroupPage::from_json(r#"{"items":[{"id":"group","code":"code","revision":"rev"}],"page":{"has_more":true,"next_cursor":"same"}}"#).unwrap()) }
    }).unwrap();
    assert!(seen.lock().unwrap().is_empty());
    assert_eq!(pager.next().await.unwrap().unwrap().id.0, "group");
    assert!(matches!(pager.next().await, Err(Error::Protocol { .. })));
    assert_eq!(seen.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn transfer_helpers_resume_without_reupload_and_preserve_publication_identity() {
    use openmis_client::transfers::{TransferOptions, UploadFile};
    let corpus: Value = serde_json::from_str(include_str!("wire-cases.json")).unwrap();
    let target = corpus
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["name"] == "api_TransferTarget")
        .unwrap()["value"]
        .clone();
    let transfer = json!({"id":"transfer","revision":"manifest-rev","target":target,"state":"uploading","chunk_bytes":8388608,
        "files":[{"file_key":"a","logical_path":"data","size_bytes":"3","first_chunk_index":"0","chunk_count":"1"},
        {"file_key":"empty","logical_path":"empty","size_bytes":"0","first_chunk_index":"1","chunk_count":"0"}],
        "received_chunks":"1","expires_at":"2026-12-30T00:00:00Z","published_resources":[]});
    let mut committed = transfer.clone();
    committed["state"] = json!("committed");
    committed["published_resources"] = json!([{"kind":"entity_file","id":"published"}]);
    let mut receipt = accepted();
    receipt["state"] = json!("completed");
    receipt["result"] = json!({"kind":"transfer","value":committed});
    let chunks = json!({"items":[{"index":"0","file_key":"a","file_offset_bytes":"0","size_bytes":"3","sha256":"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad","received_at":"2026-12-30T00:00:00Z"}],"page":{"has_more":false,"next_cursor":null}});
    let (peer, endpoint, task) = Peer::start(vec![
        (200, transfer),
        (200, chunks),
        (202, accepted()),
        (200, receipt),
    ])
    .await;
    let client = Client::new(&endpoint, options()).unwrap();
    let files = vec![
        UploadFile {
            file_key: "a".into(),
            logical_path: "data".into(),
            size: 3,
            reader: Box::pin(std::io::Cursor::new(b"abc".to_vec())),
        },
        UploadFile {
            file_key: "empty".into(),
            logical_path: "empty".into(),
            size: 0,
            reader: Box::pin(std::io::Cursor::new(Vec::new())),
        },
    ];
    let result = client
        .resume_upload(
            "transfer",
            files,
            &openmis_client::MutationOptions {
                idempotency_key: "finalize-key-0001".into(),
            },
            &TransferOptions::default(),
        )
        .await
        .unwrap();
    assert_eq!(result.published_resources[0].id.0, "published");
    let seen = peer.seen.lock().unwrap();
    assert_eq!(
        seen.iter().map(|r| r.method.as_str()).collect::<Vec<_>>(),
        ["GET", "GET", "POST", "GET"]
    );
    let finalization: Value = serde_json::from_slice(&seen[2].body).unwrap();
    assert_eq!(
        finalization["file_checksums"][1]["sha256"],
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(seen[2].headers["if-match"], "\"manifest-rev\"");
    task.abort();
}

#[cfg(feature = "blocking")]
#[tokio::test]
async fn blocking_transfer_upload_sends_chunks_and_waits_for_publication() {
    let corpus: Value = serde_json::from_str(include_str!("wire-cases.json")).unwrap();
    let target = corpus
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "api_TransferTarget")
        .unwrap()["value"]
        .clone();
    let transfer = json!({"id":"transfer","revision":"manifest-rev","target":target,"state":"created","chunk_bytes":8388608,
        "files":[{"file_key":"a","logical_path":"data","size_bytes":"3","first_chunk_index":"0","chunk_count":"1"}],
        "received_chunks":"0","expires_at":"2026-12-30T00:00:00Z","published_resources":[]});
    let mut created = accepted();
    created["state"] = json!("completed");
    created["result"] = json!({"kind":"transfer","value":transfer});
    let mut published = created.clone();
    published["result"]["value"]["state"] = json!("committed");
    published["result"]["value"]["published_resources"] =
        json!([{"kind":"entity_file","id":"published"}]);
    let (peer, endpoint, task) = Peer::start(vec![
        (202, accepted()),
        (200, created),
        (200, transfer),
        (
            200,
            json!({"items":[],"page":{"has_more":false,"next_cursor":null}}),
        ),
        (204, Value::Null),
        (202, accepted()),
        (200, published),
    ])
    .await;
    let result = tokio::task::spawn_blocking(move || {
        std::thread::spawn(move || {
            let client = openmis_client::blocking::Client::new(&endpoint, options()).unwrap();
            client.upload_files(
                openmis_client::dto::TransferTarget::from_json(&target.to_string()).unwrap(),
                vec![openmis_client::blocking::transfers::UploadFile {
                    file_key: "a".into(),
                    logical_path: "data".into(),
                    size: 3,
                    reader: Box::new(std::io::Cursor::new(b"abc".to_vec())),
                }],
                &openmis_client::MutationOptions {
                    idempotency_key: "create-key-00001".into(),
                },
                &openmis_client::MutationOptions {
                    idempotency_key: "finalize-key-0001".into(),
                },
                &openmis_client::transfers::TransferOptions::default(),
            )
        })
        .join()
        .unwrap()
    })
    .await
    .unwrap()
    .unwrap();
    assert_eq!(result.published_resources[0].id.0, "published");
    let seen = peer.seen.lock().unwrap();
    assert_eq!(
        seen.iter().map(|r| r.method.as_str()).collect::<Vec<_>>(),
        ["POST", "GET", "GET", "GET", "PUT", "POST", "GET"]
    );
    assert_eq!(seen[4].body, b"abc");
    assert_eq!(
        seen[4].headers["x-chunk-sha256"],
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    task.abort();
}
