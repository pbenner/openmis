//! Measured US3 browser/native scenarios; absence of an executor is a failure.
use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    process::{Command, Stdio},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub fn run(case: &str) -> Value {
    let settings = PathBuf::from(
        std::env::var("OPENMIS_FORMS_SETTINGS")
            .expect("Explicit private guided-form fixture settings are required"),
    );
    assert!(settings.is_absolute() && settings.is_file());
    let run_id = format!(
        "forms-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    let root = std::env::temp_dir().join(&run_id);
    fs::create_dir(&root).unwrap();
    let report_path = root.join("case.json");
    let mut child = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(["test-ui", "--client", "browser", "--suite", "forms"])
        .env("OPENMIS_FORMS_SETTINGS", settings)
        .env("OPENMIS_SCENARIO_CASE", case)
        .env("OPENMIS_SCENARIO_REPORT", &report_path)
        .env("OPENMIS_SCENARIO_RUN_ID", &run_id)
        .current_dir(&root)
        .stdin(Stdio::null())
        .stdout(fs::File::create(root.join("stdout.log")).unwrap())
        .stderr(fs::File::create(root.join("stderr.log")).unwrap())
        .spawn()
        .expect("The registered form scenario executable must run");
    let deadline = Instant::now() + Duration::from_secs(600);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if Instant::now() >= deadline {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("Form scenario timed out; evidence: {}", root.display());
        }
        std::thread::sleep(Duration::from_millis(25));
    };
    assert!(
        status.success(),
        "{case} failed; evidence: {}",
        root.display()
    );
    assert!(fs::metadata(&report_path).unwrap().len() <= 16_777_216);
    let r: Value = serde_json::from_slice(&fs::read(&report_path).unwrap()).unwrap();
    assert_eq!(r["format"], "openmis.forms-evidence/1");
    assert_eq!(r["case"], case);
    assert_eq!(r["run_id"], run_id);
    assert_eq!(r["fixture_only"], true);
    assert_eq!(r["client"]["implementation"], "shared-wasm-ui");
    assert!(!r["client"]["version"].as_str().unwrap().is_empty());
    assert!(!r["client"]["actions"].as_array().unwrap().is_empty());
    assert_eq!(
        r["reference"]["patch_id"],
        "openbis-7.0.0-openmis-null-array-history-1"
    );
    for db in ["openbis_prod", "messages_prod", "pathinfo_prod"] {
        let before = r["before"]["schema"][db].as_str().unwrap();
        assert!(before.len() == 64 && before.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_eq!(before, r["after"]["schema"][db].as_str().unwrap());
    }
    assert_eq!(r["process"]["state"], "published");
    assert_eq!(r["process"]["approval_basis"], "upstream_release");
    assert!(!r["process"]["revision"].as_str().unwrap().is_empty());
    assert_eq!(
        r["native_preservation"]["unrelated_records_unchanged"],
        true
    );
    assert_eq!(
        r["native_preservation"]["unrelated_history_unchanged"],
        true
    );
    assert_eq!(r["native_preservation"]["committed_files_unchanged"], true);
    println!("Guided form evidence: {}", report_path.display());
    r
}
