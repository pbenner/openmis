//! Public load plans are exact acceptance contracts, never measured results.
use serde_json::Value;
use std::process::Command;

fn command(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(args)
        .env_remove("OPENMIS_LOAD_SETTINGS")
        .output()
        .expect("load command executes")
}

fn plan(profile: &str, replicas: &str, extra: &[&str]) -> Value {
    let mut args = vec![
        "load",
        "--profile",
        profile,
        "--api-replicas",
        replicas,
        "--describe",
    ];
    args.extend_from_slice(extra);
    let output = command(&args);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("machine-readable plan")
}

#[test]
fn baseline_has_the_specified_population_mix_and_measurement_window() {
    let value = plan("baseline", "1", &[]);
    assert_eq!(value["state"], "planned");
    assert_eq!(value["measurement_performed"], false);
    assert_eq!(value["record_count"], 100_000);
    assert_eq!(value["sessions"], 50);
    assert_eq!(value["warmup_seconds"], 300);
    assert_eq!(value["measurement_seconds"], 1_200);
    assert!(value["operations_per_second"].is_null());
    assert_eq!(
        value["mix_percent"],
        serde_json::json!({"browse_detail":50,"typed_search":25,"mutation":15,"operation_file_metadata":10})
    );
    assert_eq!(
        value["latency_targets_ms"],
        serde_json::json!({"browse_detail":2000,"mutation":2000,"typed_search":3000})
    );
    assert_eq!(value["required_success_within_target_percent"], 95);
    assert_eq!(value["transfer_bytes"], 10_u64 * 1024 * 1024 * 1024);
    assert_eq!(value["max_stream_payload_bytes"], 16 * 1024 * 1024);
}

#[test]
fn scaled_loss_retains_the_exact_arrival_rate_and_session_population() {
    let value = plan("scaled", "4", &["--terminate-one-replica"]);
    assert_eq!(value["record_count"], 1_000_000);
    assert_eq!(value["sessions"], 500);
    assert_eq!(value["api_replicas"], 4);
    assert_eq!(value["operations_per_second"], 100);
    assert_eq!(value["terminate_replica_at_measurement_second"], 600);
    assert_eq!(value["warmup_seconds"], 300);
    assert_eq!(value["measurement_seconds"], 1200);
}

#[test]
fn cold_measurements_are_separate_and_do_not_claim_warmup() {
    let value = plan("scaled", "4", &["--cold-cache"]);
    assert_eq!(value["cache_state"], "cold");
    assert_eq!(value["warmup_seconds"], 0);
    assert_eq!(value["measurement_seconds"], 1200);
    assert_eq!(value["measurement_performed"], false);
}

#[test]
fn invalid_topology_and_unbound_runs_cannot_claim_measurement() {
    for args in [
        vec![
            "load",
            "--profile",
            "baseline",
            "--api-replicas",
            "4",
            "--describe",
        ],
        vec![
            "load",
            "--profile",
            "scaled",
            "--api-replicas",
            "1",
            "--describe",
        ],
        vec![
            "load",
            "--profile",
            "baseline",
            "--terminate-one-replica",
            "--describe",
        ],
    ] {
        let output = command(&args);
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
    }
    let output = command(&["load", "--profile", "baseline"]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("OPENMIS_LOAD_SETTINGS"));
    assert!(output.stdout.is_empty());
}
