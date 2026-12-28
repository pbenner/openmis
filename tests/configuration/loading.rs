use super::Fixture;
use openmis_server::config::Config;
use std::fs;

#[test]
fn browser_bootstrap_is_validated_and_independent_between_installations() {
    let fixture = Fixture::new();
    let first = Config::load(fixture.input()).unwrap();
    let mut input = fixture.input();
    input
        .overrides
        .insert("resources.api_base".into(), "/alternate/api/v1/".into());
    input.overrides.insert(
        "resources.login_redirect_path".into(),
        "/sign-in/finish".into(),
    );
    let second = Config::load(input).unwrap();
    assert_eq!(first.resources.bootstrap.api_base, "/api/v1/");
    assert_eq!(second.resources.bootstrap.api_base, "/alternate/api/v1/");
    for (key, value) in [
        (
            "resources.api_base",
            "https://user:secret@example.com/api/v1/",
        ),
        ("resources.api_base", "http://example.com/api/v1/"),
        ("resources.api_base", "//example.com/api/v1/"),
        ("resources.login_redirect_path", "/login/../private"),
        (
            "resources.login_redirect_path",
            "https://example.com/finish",
        ),
        ("resources.allow_loopback_http", "not-a-boolean"),
    ] {
        let mut input = fixture.input();
        input.overrides.insert(key.into(), value.into());
        let error = Config::load(input).unwrap_err();
        assert!(!error.to_string().contains("secret"));
    }
}

#[test]
fn worker_queue_limits_and_lease_heartbeat_relationship_are_validated() {
    let fixture = Fixture::new();
    let config = Config::load(fixture.input()).unwrap();
    assert!(config.worker.max_pending_jobs > 0);
    for (key, value) in [
        ("worker.max_pending_jobs", "0"),
        ("worker.heartbeat_interval_seconds", "30"),
        ("worker.max_job_seconds", "0"),
    ] {
        let mut input = fixture.input();
        input.overrides.insert(key.into(), value.into());
        assert!(Config::load(input).is_err());
    }
}

#[test]
fn q01_cli_environment_file_default_precedence_and_invalid_override() {
    let fixture = Fixture::new();
    let text = fs::read_to_string(&fixture.file)
        .unwrap()
        .replace("[http]", "[http]\nactive_requests = 21");
    fs::write(&fixture.file, text).unwrap();
    let mut input = fixture.input();
    assert_eq!(
        Config::load(input.clone()).unwrap().http.active_requests,
        21
    );
    input
        .environment
        .insert("OPENMIS_HTTP_ACTIVE_REQUESTS".into(), "33".into());
    assert_eq!(
        Config::load(input.clone()).unwrap().http.active_requests,
        33
    );
    input
        .overrides
        .insert("http.active_requests".into(), "44".into());
    assert_eq!(
        Config::load(input.clone()).unwrap().http.active_requests,
        44
    );
    input
        .overrides
        .insert("http.active_requests".into(), "broken".into());
    assert!(Config::load(input).is_err());
}

#[test]
fn q02_unknown_keys_and_bad_secrets_fail_without_echoing_values() {
    let fixture = Fixture::new();
    let mut input = fixture.input();
    input
        .environment
        .insert("TEST_CONTROL".into(), "not-a-url-secret-value".into());
    let error = Config::load(input).unwrap_err().to_string();
    assert!(error.contains("control"));
    assert!(!error.contains("secret-value"));
    let text = fs::read_to_string(&fixture.file).unwrap() + "\nmisspelled_root = 'native'\n";
    fs::write(&fixture.file, text).unwrap();
    assert!(Config::load(fixture.input()).is_err());
}

#[test]
fn q05_instances_keep_roots_and_endpoints_independent() {
    let a = Fixture::new();
    let b = Fixture::new();
    let first = Config::load(a.input()).unwrap();
    let mut second_input = b.input();
    second_input.environment.insert(
        "TEST_LEGACY".into(),
        "postgresql://reader:other-secret@localhost:55432/other_native".into(),
    );
    second_input
        .overrides
        .insert("http.bind".into(), "127.0.0.2:9876".into());
    let second = Config::load(second_input).unwrap();
    assert_eq!(first.storage.committed_root, a.root.join("native"));
    assert_eq!(second.storage.committed_root, b.root.join("native"));
    assert_ne!(
        first.legacy.read_url.database(),
        second.legacy.read_url.database()
    );
    assert_ne!(first.http.bind, second.http.bind);
    assert!(!format!("{first:?}").contains("secret-value"));
}

#[test]
fn q01_without_a_file_relative_paths_require_an_explicit_absolute_base() {
    let fixture = Fixture::new();
    let mut input = fixture.input();
    let values: toml::Value = toml::from_str(&fs::read_to_string(&fixture.file).unwrap()).unwrap();
    for (section, values) in values.as_table().unwrap() {
        for (key, value) in values.as_table().unwrap() {
            input
                .overrides
                .insert(format!("{section}.{key}"), value.as_str().unwrap().into());
        }
    }
    input.file = None;
    assert!(Config::load(input.clone()).is_err());
    input.base = Some(fixture.root.clone());
    assert_eq!(
        Config::load(input.clone()).unwrap().storage.committed_root,
        fixture.root.join("native")
    );
    input.base = None;
    for key in [
        "installation.manifest",
        "storage.committed_root",
        "storage.state_root",
        "storage.staging_root",
        "storage.cache_root",
        "storage.temporary_root",
    ] {
        let value = input.overrides.get_mut(key).unwrap();
        *value = fixture.root.join(&*value).to_str().unwrap().into();
    }
    assert!(Config::load(input).is_ok());
}

#[test]
fn q02_bad_overrides_do_not_fall_back_or_write_native_data() {
    let fixture = Fixture::new();
    let before: Vec<_> = fs::read_dir(fixture.root.join("native")).unwrap().collect();
    let mut input = fixture.input();
    input.environment.insert(
        "OPENMIS_HTTP_ACTIVE_REQUESTS".into(),
        "invalid-secret".into(),
    );
    input
        .overrides
        .insert("http.active_requests".into(), "128".into());
    let error = Config::load(input).unwrap_err().to_string();
    assert!(error.contains("environment:OPENMIS_HTTP_ACTIVE_REQUESTS"));
    assert!(!error.contains("invalid-secret"));
    let mut input = fixture.input();
    input
        .environment
        .insert("OPENMIS_UNKNOWN_SETTING".into(), "secret".into());
    assert_eq!(Config::load(input).unwrap_err().code, "unknown_key");
    assert_eq!(
        fs::read_dir(fixture.root.join("native")).unwrap().count(),
        before.len()
    );
}

#[test]
fn serve_never_loads_mutation_credentials_and_writes_stay_disabled() {
    use openmis_server::config::ProcessRole;
    let fixture = Fixture::new();
    let mut input = fixture.input();
    input.environment.remove("TEST_WORKER");
    assert!(
        Config::load_for(ProcessRole::Serve, input.clone())
            .unwrap()
            .worker
            .mutation_url
            .is_none()
    );
    assert!(Config::load_for(ProcessRole::Worker, input.clone()).is_err());
    input
        .overrides
        .insert("installation.write_admission".into(), "true".into());
    assert_eq!(
        Config::load_for(ProcessRole::Serve, input)
            .unwrap_err()
            .code,
        "write_admission_requires_verified_fencing"
    );
}

#[test]
fn authentication_configuration_is_explicit_and_credentials_stay_redacted() {
    let fixture = Fixture::new();
    let text = r#"
origin = "https://research.example"
project_authorization = true
project_authorization_users = ".*"
[[providers]]
id = "institution"
label = "Institution"
kind = "oidc"
endpoint = "https://identity.example"
client_id = "openmis"
client_secret_env = "OPENMIS_AUTH_INSTITUTION_SECRET"
redirect_uri = "https://research.example/callback"
[[bindings]]
provider_id = "institution"
subject = "stable-subject"
native_user_name = "researcher"
"#;
    let auth_file = fixture.root.join("providers.toml");
    fs::write(&auth_file, text).unwrap();
    let mut input = fixture.input();
    input
        .overrides
        .insert("auth.providers_file".into(), "providers.toml".into());
    input.environment.insert(
        "OPENMIS_AUTH_INSTITUTION_SECRET".into(),
        "private-provider-secret".into(),
    );
    let config = Config::load(input.clone()).unwrap();
    assert_eq!(config.auth.providers_file, Some(auth_file.clone()));
    assert!(!format!("{config:?}").contains("private-provider-secret"));
    assert!(
        !config
            .redacted_json()
            .to_string()
            .contains("private-provider-secret")
    );
    fs::write(
        &auth_file,
        text.replace("kind = \"oidc\"", "kind = \"unsupported\""),
    )
    .unwrap();
    assert!(Config::load(input.clone()).is_err());
    fs::write(
        &auth_file,
        text.replace(
            "https://research.example/callback",
            "https://other.example/callback",
        ),
    )
    .unwrap();
    assert!(Config::load(input.clone()).is_err());
    fs::write(&auth_file, text).unwrap();
    for values in [
        "max_sessions = 0",
        "max_sessions_per_identity = 1025",
        "max_pending_challenges = 65537",
        "max_sessions = 1\nmax_sessions_per_identity = 2",
    ] {
        fs::write(&auth_file, format!("{values}\n{text}")).unwrap();
        assert!(Config::load(input.clone()).is_err());
    }
    fs::write(&auth_file, text).unwrap();
    input.environment.remove("OPENMIS_AUTH_INSTITUTION_SECRET");
    assert!(Config::load(input.clone()).is_err());
    assert!(Config::load_for(openmis_server::config::ProcessRole::Worker, input).is_ok());
}
