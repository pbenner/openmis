//! Actual HTTP callbacks and public API exchanges; the OS browser opener is injected.
use super::{Server, Store, session};
use openmis_contracts::Wire;
use openmis_desktop::{
    Error,
    credentials::{CredentialKey, SecretStore},
    transport::NativeClient,
};
use serde_json::{Value, json};
use std::{
    net::{Ipv4Addr, TcpListener},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

fn callback_address() -> String {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    format!("http://{}/return", listener.local_addr().unwrap())
}
fn challenge() -> String {
    json!({"challenge_id":"challenge","provider_id":"fixture","mode":"browser_redirect","authorization_url":"https://identity.example/authorize?state=bound-state","expires_at":"2030-01-01T00:00:00Z"}).to_string()
}
fn input(request: &str) -> Value {
    serde_json::from_str(request.split_once("\r\n\r\n").unwrap().1).unwrap()
}
async fn respond(callback: &str) -> Result<(), Error> {
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    for query in [
        "state=wrong&code=code",
        "state=bound-state&code=one&code=two",
    ] {
        assert_eq!(
            http.get(format!("{callback}?{query}"))
                .send()
                .await
                .unwrap()
                .status(),
            400
        );
    }
    let response = http
        .get(format!(
            "{callback}?state=bound-state&code=code&session_state=provider-session"
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    assert_eq!(response.headers()["cache-control"], "no-store");
    assert!(!response.text().await.unwrap().contains("bound-state"));
    Ok(())
}
#[tokio::test]
async fn sso_uses_bound_native_callback_and_never_returns_or_logs_bearer_credentials() {
    let callback = callback_address();
    let expected = callback.clone();
    let server = Server::new(Box::new(move |request| {
        if request.starts_with("POST /api/v1/auth/sessions ") {
            let input = input(request);
            assert_eq!(input["mode"], "browser_redirect");
            assert_eq!(input["session_mode"], "bearer");
            assert_eq!(input["redirect_uri"], expected);
            (200, vec![], challenge())
        } else {
            assert!(request.starts_with("POST /api/v1/auth/sessions/complete "));
            let input = input(request);
            assert_eq!(input["challenge_id"], "challenge");
            assert_eq!(input["provider_response"]["state"], "bound-state");
            assert_eq!(input["provider_response"]["code"], "code");
            (200, vec![], session("native-sso-token").to_json().unwrap())
        }
    }));
    let profile = server
        .profile()
        .with_login_callback(Some(callback.clone()))
        .unwrap();
    let key = CredentialKey::new("instance", &profile).unwrap();
    let store = Store::default();
    let client = NativeClient::new(profile, "instance", store.clone()).unwrap();
    let result = client
        .sign_in("fixture".into(), |target| {
            assert_eq!(
                url::Url::parse(&target).unwrap().host_str(),
                Some("identity.example")
            );
            async {
                assert!(matches!(
                    client
                        .sign_in("fixture".into(), |_| async { panic!("second opener") })
                        .await,
                    Err(Error::Capacity)
                ));
                respond(&callback).await
            }
        })
        .await
        .unwrap();
    assert!(!result.to_json().unwrap().contains("native-sso-token"));
    assert_eq!(
        store.read(&key).unwrap().as_deref(),
        Some("native-sso-token")
    );
    assert_eq!(server.requests.lock().unwrap().len(), 2);
    assert!(
        !server
            .requests
            .lock()
            .unwrap()
            .iter()
            .any(|r| r.contains("native-sso-token"))
    );
}
#[tokio::test]
async fn cancel_and_profile_retirement_discard_pending_callbacks_without_completion() {
    for retire in [false, true] {
        let callback = callback_address();
        let server = Server::new(Box::new(|_| (200, vec![], challenge())));
        let client = NativeClient::new(
            server
                .profile()
                .with_login_callback(Some(callback))
                .unwrap(),
            "instance",
            Store::default(),
        )
        .unwrap();
        let result = client
            .sign_in("fixture".into(), |_| async {
                if retire {
                    client.deactivate();
                } else {
                    client.cancel_sign_in();
                }
                Ok(())
            })
            .await;
        assert!(matches!(result, Err(Error::Cancelled)));
        assert_eq!(server.requests.lock().unwrap().len(), 1);
    }
}
#[tokio::test]
async fn cancellation_during_completion_revokes_the_new_session_before_returning() {
    let entered = Arc::new(AtomicBool::new(false));
    let release = Arc::new(AtomicBool::new(false));
    let (observed, gate) = (entered.clone(), release.clone());
    let server = Server::new(Box::new(move |request| {
        if request.starts_with("POST /api/v1/auth/sessions ") {
            return (200, vec![], challenge());
        }
        if request.starts_with("DELETE /api/v1/auth/session ") {
            assert!(request.contains("authorization: Bearer cancelled-token"));
            return (204, vec![], String::new());
        }
        assert!(request.starts_with("POST /api/v1/auth/sessions/complete "));
        observed.store(true, Ordering::SeqCst);
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while !gate.load(Ordering::SeqCst) {
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        (200, vec![], session("cancelled-token").to_json().unwrap())
    }));
    let callback = callback_address();
    let profile = server
        .profile()
        .with_login_callback(Some(callback.clone()))
        .unwrap();
    let key = CredentialKey::new("instance", &profile).unwrap();
    let store = Store::default();
    let client = Arc::new(NativeClient::new(profile, "instance", store.clone()).unwrap());
    let pending = client.clone();
    let job = tokio::spawn(async move {
        pending
            .sign_in("fixture".into(), |_| async { respond(&callback).await })
            .await
    });
    tokio::time::timeout(Duration::from_secs(5), async {
        while !entered.load(Ordering::SeqCst) {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
    client.cancel_sign_in();
    release.store(true, Ordering::SeqCst);
    assert!(matches!(job.await.unwrap(), Err(Error::Cancelled)));
    assert!(store.read(&key).unwrap().is_none());
    assert_eq!(server.requests.lock().unwrap().len(), 3);
}
#[tokio::test]
async fn callbacks_need_explicit_configuration_and_sessions_cannot_bypass_native_sign_in() {
    let server = Server::new(Box::new(|_| {
        (200, vec![], session("premature-token").to_json().unwrap())
    }));
    let store = Store::default();
    let key = CredentialKey::new("instance", &server.profile()).unwrap();
    let client = NativeClient::new(server.profile(), "instance", store.clone()).unwrap();
    assert!(matches!(
        client
            .sign_in("fixture".into(), |_| async { panic!("unexpected opener") })
            .await,
        Err(Error::LoginCallbackConfiguration)
    ));
    assert!(server.requests.lock().unwrap().is_empty());
    assert!(matches!(
        client
            .request(server.request(
                "POST",
                "auth/sessions/complete",
                Some(json!({"challenge_id":"challenge"}))
            ))
            .await,
        Err(Error::Forbidden)
    ));
    let client = NativeClient::new(
        server
            .profile()
            .with_login_callback(Some(callback_address()))
            .unwrap(),
        "instance",
        store.clone(),
    )
    .unwrap();
    assert!(matches!(
        client
            .sign_in("fixture".into(), |_| async { panic!("unexpected opener") })
            .await,
        Err(Error::InvalidResponse)
    ));
    assert!(store.read(&key).unwrap().is_none());
}
