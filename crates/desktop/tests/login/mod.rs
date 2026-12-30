use openmis_desktop::{Error, login::callback::CallbackEndpoint};

#[test]
fn callbacks_require_explicit_loopback_ip_ports_and_exact_response_binding() {
    for bad in [
        "https://example.org/callback",
        "http://example.org:9000/callback",
        "http://localhost:9000/callback",
        "http://0.0.0.0:9000/callback",
        "http://127.0.0.1/callback",
        "http://127.0.0.1:0/callback",
        "http://user:secret@127.0.0.1:9000/callback",
        "http://127.0.0.1:9000/callback?query=x",
    ] {
        assert!(CallbackEndpoint::parse(bad).is_err());
    }
    let callback = CallbackEndpoint::parse("http://127.0.0.1:9000/return").unwrap();
    let good = callback
        .validate_response(
            "127.0.0.1:9000",
            "/return",
            "state=bound-state&code=code",
            "bound-state",
        )
        .unwrap();
    assert_eq!(good["code"], "code");
    for (host, path, query) in [
        (
            "other.example:9000",
            "/return",
            "state=bound-state&code=code",
        ),
        ("127.0.0.1:9000", "/wrong", "state=bound-state&code=code"),
        ("127.0.0.1:9000", "/return", "state=wrong&code=code"),
        (
            "127.0.0.1:9000",
            "/return",
            "state=bound-state&code=one&code=two",
        ),
        ("127.0.0.1:9000", "/return", "state=bound-state&code="),
    ] {
        assert!(
            callback
                .validate_response(host, path, query, "bound-state")
                .is_err()
        );
    }
    assert_eq!(
        callback
            .validate_response(
                "127.0.0.1:9000",
                "/return",
                "state=bound-state&error=access_denied",
                "bound-state"
            )
            .unwrap_err(),
        Error::Cancelled
    );
    assert!(CallbackEndpoint::parse("http://[::1]:9000/return").is_ok());
}
