//! Measured US2 scenarios. No missing fixture, executor or browser is a passing skip.
use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    process::{Command, Stdio},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub fn run(scenario: &str, case: &str, browser: bool) -> Value {
    let settings = PathBuf::from(
        std::env::var("OPENMIS_GOVERNANCE_SETTINGS")
            .expect("Explicit private governance fixture settings are required"),
    );
    assert!(settings.is_absolute() && settings.is_file());
    let run_id = format!(
        "governance-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    let root = std::env::temp_dir().join(&run_id);
    fs::create_dir(&root).unwrap();
    let report_path = root.join("case.json");
    let mut command = Command::new(env!("CARGO_BIN_EXE_xtask"));
    if browser {
        command.args(["test-ui", "--client", "browser", "--suite", scenario]);
    } else {
        command.args(["scenario", scenario]);
    }
    let mut child = command
        .env("OPENMIS_GOVERNANCE_SETTINGS", settings)
        .env("OPENMIS_SCENARIO_CASE", case)
        .env("OPENMIS_SCENARIO_REPORT", &report_path)
        .env("OPENMIS_SCENARIO_RUN_ID", &run_id)
        .current_dir(&root)
        .stdin(Stdio::null())
        .stdout(fs::File::create(root.join("stdout.log")).unwrap())
        .stderr(fs::File::create(root.join("stderr.log")).unwrap())
        .spawn()
        .expect("The registered scenario executable must run");
    let deadline = Instant::now() + Duration::from_secs(600);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if Instant::now() >= deadline {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!(
                "Governance scenario timed out; evidence: {}",
                root.display()
            );
        }
        std::thread::sleep(Duration::from_millis(25));
    };
    assert!(
        status.success(),
        "{case} failed; evidence: {}",
        root.display()
    );
    assert!(fs::metadata(&report_path).unwrap().len() <= 16_777_216);
    let report: Value = serde_json::from_slice(&fs::read(&report_path).unwrap()).unwrap();
    assert_eq!(report["format"], "openmis.governance-evidence/1");
    assert_eq!(report["case"], case);
    assert_eq!(report["run_id"], run_id);
    assert_eq!(report["fixture_only"], true);
    assert_eq!(
        report["review_provider"],
        "controlled-source-review-fixture"
    );
    assert_eq!(
        report["reference"]["patch_id"],
        "openbis-7.0.0-openmis-null-array-history-1"
    );
    assert_eq!(report["before"]["schema"], report["after"]["schema"]);
    for database in ["openbis_prod", "messages_prod", "pathinfo_prod"] {
        let digest = report["before"]["schema"][database].as_str().unwrap();
        assert!(digest.len() == 64 && digest.bytes().all(|b| b.is_ascii_hexdigit()));
    }
    if browser {
        assert_eq!(report["client"]["kind"], "browser");
        assert_eq!(report["client"]["implementation"], "shared-wasm-ui");
        assert!(!report["client"]["version"].as_str().unwrap().is_empty());
        assert!(!report["client"]["actions"].as_array().unwrap().is_empty());
    }
    println!("Governance evidence: {}", report_path.display());
    report
}
