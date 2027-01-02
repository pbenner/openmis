use super::Fixture;
use std::process::Command;

fn check(f: &Fixture) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_openmis-server"));
    c.current_dir(&f.root)
        .env_clear()
        .args(["config", "check", "--config"])
        .arg(&f.file)
        .env(
            "READER",
            "postgresql://reader:secret-value@localhost/research",
        )
        .env(
            "CONTROL",
            "postgresql://runtime:secret-value@localhost/meta",
        )
        .env(
            "SETUP",
            "postgresql://setup:secret-value@localhost/postgres",
        );
    c
}
fn standalone() -> Fixture {
    let f = Fixture::new();
    std::fs::write(
        &f.file,
        r#"
[installation]
mode="standalone"
[http]
bind="127.0.0.1:0"
[standalone]
maintenance_database="postgres"
database_name="research"
read_url_env="READER"
bootstrap_url_env="SETUP"
[control]
database_name="meta"
url_env="CONTROL"
[storage]
state_root="fresh/state"
staging_root="fresh/staging"
cache_root="fresh/cache"
temporary_root="fresh/tmp"
"#,
    )
    .unwrap();
    f
}
#[test]
fn explicit_modes_offline_precedence_and_no_side_effects() {
    let old = Fixture::new();
    let out = check(&old)
        .envs(old.input().environment)
        .args(["--set", "installation.mode=openbis"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let f = standalone();
    let out = check(&f)
        .env("OPENMIS_HTTP_ACTIVE_REQUESTS", "31")
        .args(["--set", "http.active_requests=64"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let value: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(value["installation"]["mode"], "standalone");
    assert_eq!(value["http"]["active_requests"], 64);
    assert!(!value.to_string().contains("secret-value"));
    assert!(!f.root.join("fresh").exists());
}
#[test]
fn rejects_mixed_or_unsafe_inputs() {
    let f = standalone();
    for item in [
        "legacy.max_connections=3",
        "installation.manifest=manifest.json",
        "installation.mode=openbis",
        "installation.mode=unknown",
        "standalone.database_name=template1",
        "standalone.database_name=meta",
        "standalone.admin_subject=private-subject",
        "standalone.expected_installation_id=",
        "standalone.maintenance_database=other",
        "storage.temporary_root=fresh/state/tmp",
        "storage.staging_root=../stage",
        "http.active_requests=bad",
        "standalone.database_name=xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx",
    ] {
        let out = check(&f).args(["--set", item]).output().unwrap();
        assert!(!out.status.success(), "{item}");
        assert!(!String::from_utf8_lossy(&out.stderr).contains("private-subject"));
    }
    assert!(!f.root.join("fresh").exists());
}

#[test]
fn rejects_ambiguous_endpoint_overrides() {
    let f = standalone();
    for suffix in [
        "?user=reader",
        "?port=5432&port=5432",
        "?host=other",
        "?options=-c%20role=reader",
        "#ignored",
    ] {
        let out = check(&f)
            .env(
                "READER",
                format!("postgresql://reader:secret-value@localhost/research{suffix}"),
            )
            .output()
            .unwrap();
        assert!(!out.status.success(), "{suffix}");
        assert!(!String::from_utf8_lossy(&out.stderr).contains("secret-value"));
    }
}
