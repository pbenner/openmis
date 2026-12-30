//! T117: the web view gets scoped operations and opaque file selections, never
//! arbitrary credentials, host paths, shell commands or unrestricted HTTP.
mod capabilities;
mod credentials;
mod login;
mod selections;
mod transport;

use openmis_desktop::{
    bridge::{BridgeRequest, Policy},
    profiles::{Directories, Profile},
};
use std::collections::BTreeMap;

fn profile(endpoint: &str) -> Profile {
    Profile::new("research", "Research workspace", endpoint, false).unwrap()
}
fn request(url: &str) -> BridgeRequest {
    BridgeRequest {
        method: "GET".into(),
        url: url.into(),
        headers: BTreeMap::new(),
        body: None,
    }
}

#[test]
fn selected_profile_confines_requests_even_after_url_normalization() {
    let policy = Policy::new(profile("https://research.example/openmis/api/v1/"));
    let good = "https://research.example/openmis/api/v1/entities/objects/a%2Fb?limit=20";
    assert!(policy.authorize(&request(good)).is_ok());
    for bad in [
        "https://other.example/openmis/api/v1/capabilities",
        "https://research.example:444/openmis/api/v1/capabilities",
        "http://research.example/openmis/api/v1/capabilities",
        "https://research.example/openmis/api/v10/capabilities",
        "https://research.example/openmis/api/v1/../private",
        "https://research.example/openmis/api/v1/%2e%2e/private",
        "https://research.example/openmis/api/v1/entities/%00",
        "https://user:secret@research.example/openmis/api/v1/capabilities",
        "https://research.example/openmis/api/v1/capabilities#fragment",
        "https://research.example/openmis/api/v1/execute-shell",
        "file:///etc/passwd",
        "shell:whoami",
    ] {
        assert!(policy.authorize(&request(bad)).is_err(), "accepted {bad}");
    }
}

#[test]
fn native_transport_owns_sensitive_headers_and_protocol_limits() {
    let policy = Policy::new(profile("https://research.example/api/v1/"));
    for name in [
        "Authorization",
        "Cookie",
        "Host",
        "Origin",
        "Content-Length",
        "X-CSRF-Token",
        "Proxy-Authorization",
        "Connection",
        "X-Unknown",
    ] {
        let mut r = request("https://research.example/api/v1/capabilities");
        r.headers.insert(name.into(), "injected".into());
        assert!(policy.authorize(&r).is_err(), "accepted {name}");
    }
    for method in ["CONNECT", "TRACE", "OPTIONS", "GET\r\nHost: evil"] {
        let mut r = request("https://research.example/api/v1/capabilities");
        r.method = method.into();
        assert!(policy.authorize(&r).is_err());
    }
    let mut r = request("https://research.example/api/v1/entities/objects/one");
    r.method = "PATCH".into();
    r.body = Some("{}".into());
    r.headers
        .insert("if-match".into(), "\"native-revision\"".into());
    r.headers
        .insert("idempotency-key".into(), "retained-key".into());
    assert!(policy.authorize(&r).is_ok());
    r.headers
        .insert("if-match".into(), "revision\r\nHost: evil".into());
    assert!(policy.authorize(&r).is_err());
    r.headers.remove("if-match");
    r.body = Some("x".repeat(Policy::MAX_REQUEST_BYTES + 1));
    assert!(policy.authorize(&r).is_err());
}

#[test]
fn profiles_are_explicit_and_never_serialize_credentials() {
    for bad in [
        "/api/v1/",
        "https://user:password@example.org/api/v1/",
        "https://example.org/api/v1/?token=x",
        "https://example.org/api/v1/#x",
        "http://example.org/api/v1/",
        "file:///tmp/server",
        "https://example.org/api/v1/../",
    ] {
        assert!(Profile::new("one", "One", bad, false).is_err());
    }
    assert!(Profile::new("../one", "One", "https://example.org/api/v1/", false).is_err());
    assert!(Profile::new("one", "One", "http://localhost:3000/api/v1/", false).is_err());
    assert!(Profile::new("one", "One", "http://localhost:3000/api/v1/", true).is_ok());
    assert!(Profile::new("one", "One", "http://[::1]:3000/api/v1/", true).is_ok());
    let p = profile("https://research.example/api/v1/");
    let mut value = serde_json::to_value(p).unwrap();
    value["token"] = "secret".into();
    assert!(serde_json::from_value::<Profile>(value).is_err());
}

#[test]
fn explicit_roots_are_independent_absolute_and_not_assumed_from_cwd() {
    let root = tempfile::tempdir().unwrap();
    let a = Directories::new(
        root.path().join("instance a ü/preferences"),
        root.path().join("instance a ü/cache"),
    )
    .unwrap();
    let b = Directories::new(
        root.path().join("instance b/preferences"),
        root.path().join("instance b/cache"),
    )
    .unwrap();
    assert_ne!(a.preferences(), b.preferences());
    assert_ne!(a.cache(), b.cache());
    assert!(Directories::new("relative".into(), root.path().join("cache")).is_err());
    assert!(Directories::new(root.path().into(), root.path().join("nested")).is_err());
    assert!(Directories::new(root.path().join("same"), root.path().join("same")).is_err());
    assert!(
        Directories::new(
            root.path().join("cache/../config"),
            root.path().join("cache")
        )
        .is_err()
    );
    assert!(
        !a.preferences().exists(),
        "validation must not create directories"
    );
}

#[test]
fn contract_negotiation_precedes_protected_calls_and_is_profile_local() {
    let mut a = Policy::new(profile("https://a.example/api/v1/"));
    let b = Policy::new(profile("https://b.example/api/v1/"));
    assert!(a.require_operation("list_entities").is_err());
    assert!(a.negotiate("2", &["list_entities".into()]).is_err());
    a.negotiate("1", &["list_entities".into()]).unwrap();
    assert!(a.require_operation("list_entities").is_ok());
    assert!(a.require_operation("update_entity").is_err());
    assert!(b.require_operation("list_entities").is_err());
    assert!(a.negotiate("1.invalid", &["update_entity".into()]).is_err());
    assert!(
        a.require_operation("list_entities").is_err(),
        "failed renegotiation invalidates the old contract"
    );
}
