//! Execute a measured SDK/native scenario; missing execution is always a failure.
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::{Command, Stdio},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub fn run(case: &str) -> Value {
    let settings = PathBuf::from(
        std::env::var("OPENMIS_SDK_SETTINGS")
            .expect("Explicit private SDK/native fixture settings are required"),
    );
    assert!(settings.is_absolute() && settings.is_file());
    let configuration: Value = serde_json::from_slice(&fs::read(&settings).unwrap()).unwrap();
    let timeout_seconds = configuration
        .get("scenario_timeout_seconds")
        .map_or(1800, |v| {
            v.as_u64()
                .expect("Scenario timeout must be an unsigned integer")
        });
    assert!(
        (30..=14400).contains(&timeout_seconds),
        "Scenario timeout must be 30–14400 seconds"
    );
    let run_id = format!(
        "automation-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    let root = std::env::temp_dir().join(&run_id);
    fs::create_dir(&root).unwrap();
    let output = root.join("case.json");
    let mut child = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args([
            "scenario",
            "sdk-parity",
            "--clients",
            "rust-async,rust-blocking,python-sync,python-async",
        ])
        .env("OPENMIS_SDK_SETTINGS", settings)
        .env("OPENMIS_SCENARIO_CASE", case)
        .env("OPENMIS_SCENARIO_RUN_ID", &run_id)
        .env("OPENMIS_SCENARIO_REPORT", &output)
        .current_dir(&root)
        .stdin(Stdio::null())
        .stdout(fs::File::create(root.join("stdout.log")).unwrap())
        .stderr(fs::File::create(root.join("stderr.log")).unwrap())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(timeout_seconds);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if Instant::now() >= deadline {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("Native automation timed out; evidence: {}", root.display());
        }
        std::thread::sleep(Duration::from_millis(25));
    };
    assert!(
        status.success(),
        "{case} failed; evidence: {}",
        root.display()
    );
    assert!(fs::metadata(&output).unwrap().len() <= 16_777_216);
    let value: Value = serde_json::from_slice(&fs::read(&output).unwrap()).unwrap();
    assert_eq!(value["format"], "openmis.automation-evidence/1");
    assert_eq!(value["state"], "passed");
    assert_eq!(value["case"], case);
    assert_eq!(value["run_id"], run_id);
    assert_eq!(value["fixture_only"], true);
    assert_eq!(value["compatibility_certified"], false);
    assert_eq!(
        value["reference"]["patch_id"],
        "openbis-7.0.0-openmis-null-array-history-1"
    );
    for field in [
        "source_files",
        "client_builds",
        "requests",
        "native_readback",
        "handback",
    ] {
        assert!(!value[field].is_null(), "Missing measured {field}");
    }
    for db in ["openbis_prod", "messages_prod", "pathinfo_prod"] {
        assert!(
            value["before"]["schema"][db]
                .as_str()
                .is_some_and(|s| s.len() == 64)
        );
        assert_eq!(value["before"]["schema"][db], value["after"]["schema"][db]);
    }
    assert_eq!(value["unresolved_participants"], json!([]));
    assert_eq!(value["handback"]["state"], "legacy_active");
    value
}
