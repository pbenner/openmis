use super::credentials::{Store, session};
mod files;
mod login;
mod metadata;
use openmis_contracts::Wire;
use openmis_desktop::{
    bridge::BridgeRequest,
    credentials::{CredentialKey, SecretStore},
    profiles::Profile,
    transport::NativeClient,
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    io::{Read, Write},
    net::TcpListener,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

type Handler = Box<dyn Fn(&str) -> (u16, Vec<(String, String)>, String) + Send>;
struct Server {
    address: String,
    requests: Arc<Mutex<Vec<String>>>,
    stop: Arc<AtomicBool>,
    worker: Option<thread::JoinHandle<()>>,
}
impl Server {
    fn new(handler: Handler) -> Self {
        let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
        let address = format!("http://{}/api/v1/", listener.local_addr().unwrap());
        listener.set_nonblocking(true).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let requests = Arc::new(Mutex::new(vec![]));
        let observed = requests.clone();
        let worker = thread::spawn(move || {
            while !flag.load(Ordering::SeqCst) {
                let (mut socket, _) = match listener.accept() {
                    Ok(value) => value,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                        continue;
                    }
                    Err(e) => panic!("{e}"),
                };
                socket
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                socket
                    .set_write_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                let mut bytes = Vec::new();
                let mut chunk = [0; 65_536];
                loop {
                    let n = socket.read(&mut chunk).unwrap();
                    if n == 0 {
                        break;
                    }
                    bytes.extend_from_slice(&chunk[..n]);
                    let text = String::from_utf8_lossy(&bytes);
                    if let Some((headers, body)) = text.split_once("\r\n\r\n") {
                        let length = headers
                            .lines()
                            .find_map(|line| {
                                line.to_ascii_lowercase()
                                    .strip_prefix("content-length: ")
                                    .and_then(|v| v.parse::<usize>().ok())
                            })
                            .unwrap_or(0);
                        if body.len() >= length {
                            break;
                        }
                    }
                    assert!(
                        bytes.len() <= openmis_desktop::transfers::CHUNK_BYTES as usize + 65_536
                    );
                }
                let request = String::from_utf8(bytes).unwrap();
                observed.lock().unwrap().push(request.clone());
                let (status, headers, body) = handler(&request);
                let mut response = format!("HTTP/1.1 {status} Fixture\r\nConnection: close\r\n");
                if !headers
                    .iter()
                    .any(|(key, _)| key.eq_ignore_ascii_case("content-type"))
                {
                    response.push_str("Content-Type: application/json\r\n");
                }
                if !headers.iter().any(|(key, _)| {
                    key.eq_ignore_ascii_case("content-length")
                        || key.eq_ignore_ascii_case("transfer-encoding")
                }) {
                    response.push_str(&format!("Content-Length: {}\r\n", body.len()));
                }
                for (key, value) in headers {
                    response.push_str(&format!("{key}: {value}\r\n"));
                }
                response.push_str("\r\n");
                response.push_str(&body);
                let _ = socket.write_all(response.as_bytes());
            }
        });
        Self {
            address,
            requests,
            stop,
            worker: Some(worker),
        }
    }
    fn profile(&self) -> Profile {
        Profile::new("profile", "Fixture", &self.address, true).unwrap()
    }
    fn request(&self, method: &str, path: &str, body: Option<Value>) -> BridgeRequest {
        BridgeRequest {
            method: method.into(),
            url: format!("{}{path}", self.address),
            headers: BTreeMap::from([("content-type".into(), "application/json".into())]),
            body: body.map(|v| v.to_string()),
        }
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        self.worker.take().unwrap().join().unwrap();
    }
}
fn capabilities(version: &str) -> String {
    json!({"api_version":version,"server_version":"fixture","installation_id":"installation","active_family":"openmis","write_mode":"enabled","epoch":"1","entity_kinds":[],"property_kinds":[],"operations":["list_entities"],"features":[],"search_index_state":"ready","model_revision":"1","max_page_size":200,"transfer_chunk_bytes":8388608}).to_string()
}

#[tokio::test]
async fn unsupported_session_recheck_revokes_credentials_and_negotiated_operations() {
    let server = Server::new(Box::new(|request| {
        if request.starts_with("GET /api/v1/capabilities ") {
            return (200, vec![], capabilities("1"));
        }
        let mut response = session("unexpected-token");
        response.mode = openmis_contracts::dto::SessionMode::Cookie;
        (200, vec![], response.to_json().unwrap())
    }));
    let store = Store::default();
    let key = CredentialKey::new("instance", &server.profile()).unwrap();
    store.write(&key, "previous-token").unwrap();
    let client = NativeClient::new(server.profile(), "instance", store.clone()).unwrap();
    client
        .request(server.request("GET", "capabilities", None))
        .await
        .unwrap();
    assert!(matches!(
        client
            .request(server.request("GET", "auth/session", None))
            .await,
        Err(openmis_desktop::Error::InvalidResponse)
    ));
    assert!(store.read(&key).unwrap().is_none());
    assert!(matches!(
        client
            .request(server.request("GET", "entities/objects", None))
            .await,
        Err(openmis_desktop::Error::Incompatible)
    ));
    assert_eq!(server.requests.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn real_http_keeps_bearer_tokens_native_and_negotiates_before_protected_requests() {
    let server = Server::new(Box::new(|request| {
        if request.starts_with("POST /api/v1/auth/sessions ") {
            let input: Value =
                serde_json::from_str(request.split_once("\r\n\r\n").unwrap().1).unwrap();
            assert_eq!(input["session_mode"], "bearer");
            (
                200,
                vec![
                    ("Set-Cookie".into(), "unwanted-cookie".into()),
                    ("X-CSRF-Token".into(), "unwanted-csrf".into()),
                ],
                session("fixture-token").to_json().unwrap(),
            )
        } else if request.starts_with("GET /api/v1/capabilities ") {
            (200, vec![], capabilities("1"))
        } else {
            (200, vec![], "{\"items\":[]}".into())
        }
    }));
    let store = Store::default();
    let key = CredentialKey::new("instance", &server.profile()).unwrap();
    let client = NativeClient::new(server.profile(), "instance", store.clone()).unwrap();
    assert!(
        client
            .request(server.request("GET", "entities/objects", None))
            .await
            .is_err()
    );
    assert!(server.requests.lock().unwrap().is_empty());
    let result=client.request(server.request("POST","auth/sessions",Some(json!({"provider_id":"fixture","mode":"credentials","session_mode":"cookie","user_name":"researcher","password":"fixture-password"})))).await.unwrap();
    assert!(!result.body.contains("fixture-token"));
    assert!(!result.headers.contains_key("set-cookie"));
    assert!(!result.headers.contains_key("x-csrf-token"));
    assert_eq!(store.read(&key).unwrap().as_deref(), Some("fixture-token"));
    client
        .request(server.request("GET", "capabilities", None))
        .await
        .unwrap();
    client
        .request(server.request("GET", "entities/objects", None))
        .await
        .unwrap();
    let requests = server.requests.lock().unwrap();
    assert!(requests[1].contains("authorization: Bearer fixture-token"));
    assert!(!requests[1].contains("cookie:"));
}

#[tokio::test]
async fn redirects_oversized_replies_and_wrong_versions_do_not_enable_protected_calls() {
    for mode in ["redirect", "oversized", "wrong-version"] {
        let server = Server::new(Box::new(move |_| match mode {
            "redirect" => (
                302,
                vec![("Location".into(), "https://other.example/private".into())],
                "".into(),
            ),
            "oversized" => (
                200,
                vec![("Content-Length".into(), "999999999".into())],
                "".into(),
            ),
            _ => (200, vec![], capabilities("2")),
        }));
        let client = NativeClient::new(server.profile(), "instance", Store::default()).unwrap();
        assert!(
            client
                .request(server.request("GET", "capabilities", None))
                .await
                .is_err()
        );
        assert!(
            client
                .request(server.request("GET", "entities/objects", None))
                .await
                .is_err()
        );
        assert_eq!(server.requests.lock().unwrap().len(), 1);
    }
}

#[tokio::test]
async fn a_retired_profile_client_cannot_reuse_its_server_or_credentials() {
    let server = Server::new(Box::new(|_| (200, vec![], capabilities("1"))));
    let client = NativeClient::new(server.profile(), "instance", Store::default()).unwrap();
    client.deactivate();
    assert!(
        client
            .request(server.request("GET", "capabilities", None))
            .await
            .is_err()
    );
    assert!(server.requests.lock().unwrap().is_empty());
}

fn login(server: &Server) -> BridgeRequest {
    server.request("POST","auth/sessions",Some(json!({"provider_id":"fixture","mode":"credentials","session_mode":"bearer","user_name":"researcher","password":"fixture-password"})))
}

#[tokio::test]
async fn lost_logout_reply_clears_the_native_session_and_reports_uncertain_revocation() {
    let server = Server::new(Box::new(|request| {
        if request.starts_with("DELETE ") {
            (
                200,
                vec![("Content-Length".into(), "100".into())],
                "".into(),
            )
        } else {
            (200, vec![], session("fixture-token").to_json().unwrap())
        }
    }));
    let store = Store::default();
    let key = CredentialKey::new("instance", &server.profile()).unwrap();
    let client = NativeClient::new(server.profile(), "instance", store.clone()).unwrap();
    client.request(login(&server)).await.unwrap();
    assert_eq!(store.read(&key).unwrap().as_deref(), Some("fixture-token"));
    let error = client
        .request(server.request("DELETE", "auth/session", None))
        .await
        .err()
        .unwrap();
    assert_eq!(error, openmis_desktop::Error::LogoutIncomplete);
    assert!(store.read(&key).unwrap().is_none());
    assert!(
        client
            .request(server.request("GET", "entities/objects", None))
            .await
            .is_err()
    );
    assert_eq!(server.requests.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn a_delayed_login_response_cannot_restore_a_retired_profile() {
    let (ready, mut waiting) = tokio::sync::mpsc::channel(1);
    let (release, held) = std::sync::mpsc::channel();
    let server = Server::new(Box::new(move |_| {
        ready.blocking_send(()).unwrap();
        held.recv_timeout(Duration::from_secs(5)).unwrap();
        (200, vec![], session("late-token").to_json().unwrap())
    }));
    let store = Store::default();
    let key = CredentialKey::new("instance", &server.profile()).unwrap();
    let client = Arc::new(NativeClient::new(server.profile(), "instance", store.clone()).unwrap());
    let task_client = client.clone();
    let request = login(&server);
    let pending = tokio::spawn(async move { task_client.request(request).await });
    tokio::time::timeout(Duration::from_secs(5), waiting.recv())
        .await
        .unwrap()
        .unwrap();
    client.deactivate();
    release.send(()).unwrap();
    let error = pending.await.unwrap().err().unwrap();
    assert_eq!(error, openmis_desktop::Error::SessionExpired);
    assert!(store.read(&key).unwrap().is_none());
}

#[tokio::test]
async fn server_revocation_discards_credentials_before_returning_to_the_webview() {
    let server = Server::new(Box::new(|request| {
        if request.starts_with("POST ") {
            (200, vec![], session("fixture-token").to_json().unwrap())
        } else {
            (401, vec![], "{}".into())
        }
    }));
    let store = Store::default();
    let key = CredentialKey::new("instance", &server.profile()).unwrap();
    let client = NativeClient::new(server.profile(), "instance", store.clone()).unwrap();
    client.request(login(&server)).await.unwrap();
    assert_eq!(
        client
            .request(server.request("GET", "auth/session", None))
            .await
            .err()
            .unwrap(),
        openmis_desktop::Error::SessionExpired
    );
    assert!(store.read(&key).unwrap().is_none());
}
