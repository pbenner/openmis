use std::process::Command;

#[path = "../../../tests/support/mod.rs"]
mod support;

fn xtask(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(args)
        .output()
        .expect("xtask must execute")
}

#[test]
fn help_describes_the_planned_commands() {
    let output = xtask(&["--help"]);
    assert!(output.status.success());
    let help = String::from_utf8_lossy(&output.stdout);
    for name in [
        "fixture",
        "contract",
        "scenario",
        "desktop",
        "test-ui",
        "load",
        "acceptance-report",
    ] {
        assert!(help.contains(name), "missing command {name}");
    }
}

#[test]
fn unimplemented_acceptance_commands_cannot_report_success() {
    let cases: &[&[&str]] = &[
        &["ui", "build"],
        &["desktop", "build", "--format", "deb"],
        &["test-ui", "--client", "browser", "--suite", "core"],
        &[
            "scenario",
            "files",
            "--size",
            "10GiB",
            "--include-afs-lifecycle",
        ],
        &[
            "scenario",
            "sdk-parity",
            "--clients",
            "rust-async,rust-blocking,python-sync,python-async",
        ],
        &[
            "load",
            "--profile",
            "scaled",
            "--api-replicas",
            "4",
            "--terminate-one-replica",
        ],
        &["acceptance-report"],
    ];
    for args in cases {
        let output = xtask(args);
        assert!(!output.status.success(), "false success for {args:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("not implemented"),
            "unsupported interface: {args:?}"
        );
    }
}

#[test]
fn native_scenarios_require_explicit_bindings_and_mutation_scope() {
    let output = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(["fixture", "verify-read-only", "--target", "openbis-7.0.0"])
        .env_remove("OPENMIS_FIXTURE_CONFIG")
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("OPENMIS_FIXTURE_CONFIG"));
    assert!(output.stdout.is_empty());
    for args in [
        vec![
            "fixture",
            "verify-read-only",
            "--target",
            "openbis-7.0.0",
            "--case",
            "nullable-array-history",
        ],
        vec!["scenario", "roundtrip", "--target", "openbis-7.0.0"],
    ] {
        let output = xtask(&args);
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("--fixture-only"));
        assert!(output.stdout.is_empty());
    }
}

#[test]
fn schema_scope_passes_but_unimplemented_release_coverage_fails() {
    let schema = xtask(&["contract", "validate", "--scope", "schemas"]);
    assert!(
        schema.status.success(),
        "{}",
        String::from_utf8_lossy(&schema.stderr)
    );
    let full = xtask(&["contract", "validate"]);
    assert!(!full.status.success());
    assert!(String::from_utf8_lossy(&full.stderr).contains("Coverage incomplete"));
}

#[test]
fn native_fixture_requires_explicit_absolute_configuration() {
    for args in [
        vec![
            "fixture",
            "prepare",
            "--target",
            "openbis-7.0.0",
            "--config",
            "relative.json",
        ],
        vec!["fixture", "inspect", "--all", "--config", "relative.json"],
        vec![
            "fixture",
            "seed",
            "--target",
            "openbis-7.0.0",
            "--profile",
            "acceptance",
            "--config",
            "relative.json",
        ],
    ] {
        let output = xtask(&args);
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("must be absolute"));
    }
}

#[test]
fn fixture_manifest_uses_release_digest_and_optional_commit() {
    let _environment_entry_point = support::reference_manifest;
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root =
        std::env::temp_dir().join(format!("openmis manifest ü {} {nonce}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let path = root.join("manifest.json");
    for file in ["schema.json", "storage.json", "oracle.json"] {
        std::fs::write(root.join(file), "{}").unwrap();
    }
    let mut payload = serde_json::json!({
        "release": "7.0.0",
        "release_bundle_sha256": support::REFERENCE_RELEASE_SHA256,
        "source_commit": null,
        "schema_manifest": "schema.json",
        "storage_manifest": "storage.json",
        "oracle_observations": "oracle.json"
    });
    std::fs::write(&path, serde_json::to_vec(&payload).unwrap()).unwrap();
    assert_eq!(support::load_reference_manifest(&path).unwrap(), payload);
    payload["release_bundle_sha256"] = serde_json::Value::Null;
    payload["source_commit"] = "48c5cfca9c0b251828ba08535e542beb70f5c6e0".into();
    std::fs::write(&path, serde_json::to_vec(&payload).unwrap()).unwrap();
    assert!(
        support::load_reference_manifest(&path)
            .unwrap_err()
            .to_string()
            .contains("release bundle SHA-256")
    );
    payload["release_bundle_sha256"] = support::REFERENCE_RELEASE_SHA256.into();
    payload["source_commit"] = false.into();
    std::fs::write(&path, serde_json::to_vec(&payload).unwrap()).unwrap();
    assert!(
        support::load_reference_manifest(&path)
            .unwrap_err()
            .to_string()
            .contains("source commit")
    );
    assert!(
        support::load_reference_manifest(std::path::Path::new("manifest.json"))
            .unwrap_err()
            .to_string()
            .contains("absolute")
    );
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn malformed_requests_are_rejected_before_execution() {
    for args in [
        vec!["fixture", "prepare"],
        vec!["desktop", "build", "--format", "exe"],
        vec!["load", "--profile", "scaled", "--api-replicas", "0"],
        vec!["unexpected-command"],
    ] {
        let output = xtask(&args);
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("error:"));
    }
}

#[test]
fn installation_fencing_requires_explicit_private_configuration() {
    let output = xtask(&["fence", "--config", "relative.json"]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("absolute operator configuration"));
    let root = std::env::temp_dir().join(format!("openmis-fence-cli-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let config = root.join("operator.json");
    std::fs::write(&config, r#"{"unexpected":"never-echo-this-secret"}"#).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&config, std::fs::Permissions::from_mode(0o644)).unwrap();
    let output = xtask(&["fence", "--config", config.to_str().unwrap()]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("0600"));
    assert!(!String::from_utf8_lossy(&output.stderr).contains("never-echo-this-secret"));
    std::fs::set_permissions(&config, std::fs::Permissions::from_mode(0o600)).unwrap();
    let output = xtask(&["fence", "--config", config.to_str().unwrap()]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("unexpected fields"));
    assert!(!String::from_utf8_lossy(&output.stderr).contains("never-echo-this-secret"));
}

#[test]
fn recovery_requires_fresh_absolute_evidence_and_private_worker_settings() {
    let output = xtask(&[
        "scenario",
        "recovery",
        "--fault-points",
        "before-prepare",
        "--fixture-only",
    ]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("--case-report"));
    let output = xtask(&[
        "scenario",
        "recovery",
        "--fault-points",
        "before-prepare",
        "--case-report",
        "relative.json",
        "--fixture-only",
    ]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("absolute"));
    let root = std::env::temp_dir().join(format!("recovery-config-test-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let path = root.join("worker.json");
    std::fs::write(&path, r#"{"unexpected":"never-echo-private-connection"}"#).unwrap();
    use std::os::unix::fs::PermissionsExt;
    for mode in [0o644, 0o600] {
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
        let output = xtask(&[
            "recovery-worker",
            "--config",
            path.to_str().unwrap(),
            "--action",
            "recover",
        ]);
        assert!(!output.status.success());
        assert!(!String::from_utf8_lossy(&output.stderr).contains("never-echo-private-connection"));
    }
}

#[test]
fn handover_requires_a_private_local_operator_configuration() {
    let args = [
        "handover",
        "--target",
        "openbis-7.0.0",
        "--to",
        "openmis",
        "--fixture-only",
    ];
    let output = xtask(&args);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("--operator-config"));
    let mut relative = args.to_vec();
    relative.extend(["--operator-config", "relative.json"]);
    let output = xtask(&relative);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("absolute"));
    let root = std::env::temp_dir().join(format!("handover-config-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let path = root.join("operator.json");
    std::fs::write(
        &path,
        r#"{"unexpected":"never-echo-private-handover-input"}"#,
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    for (mode, diagnostic) in [(0o644, "0600"), (0o600, "unexpected fields")] {
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
        let mut selected = args.to_vec();
        selected.extend(["--operator-config", path.to_str().unwrap()]);
        let output = xtask(&selected);
        assert!(!output.status.success());
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(error.contains(diagnostic));
        assert!(!error.contains("never-echo-private-handover-input"));
    }
}
