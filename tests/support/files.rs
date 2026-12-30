//! US4 measured scenarios. Missing implementations and inputs fail explicitly.
use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    process::{Command, Stdio},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub fn run(case: &str, arguments: &[&str]) -> Value {
    let settings = PathBuf::from(
        std::env::var("OPENMIS_FILES_SETTINGS")
            .expect("Explicit private search/file fixture settings are required"),
    );
    assert!(settings.is_absolute() && settings.is_file());
    let run_id = format!(
        "files-{}-{}",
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
        .args(arguments)
        .env("OPENMIS_FILES_SETTINGS", settings)
        .env("OPENMIS_SCENARIO_CASE", case)
        .env("OPENMIS_SCENARIO_RUN_ID", &run_id)
        .env("OPENMIS_SCENARIO_REPORT", &output)
        .current_dir(&root)
        .stdin(Stdio::null())
        .stdout(fs::File::create(root.join("stdout.log")).unwrap())
        .stderr(fs::File::create(root.join("stderr.log")).unwrap())
        .spawn()
        .expect("The registered search/file scenario must execute");
    let deadline = Instant::now() + Duration::from_secs(1800);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if Instant::now() >= deadline {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("File scenario timed out; evidence: {}", root.display());
        }
        std::thread::sleep(Duration::from_millis(25));
    };
    assert!(
        status.success(),
        "{case} failed; evidence: {}",
        root.display()
    );
    assert!(fs::metadata(&output).unwrap().len() <= 16_777_216);
    let report: Value = serde_json::from_slice(&fs::read(&output).unwrap()).unwrap();
    assert_eq!(report["format"], "openmis.files-evidence/1");
    assert_eq!(report["state"], "passed");
    assert_eq!(report["case"], case);
    assert_eq!(report["run_id"], run_id);
    assert_eq!(report["fixture_only"], true);
    assert_eq!(report["compatibility_certified"], false);
    assert_eq!(
        report["reference"]["patch_id"],
        "openbis-7.0.0-openmis-null-array-history-1"
    );
    assert_eq!(report["before"]["schema"], report["after"]["schema"]);
    for db in ["openbis_prod", "messages_prod", "pathinfo_prod"] {
        let value = report["before"]["schema"][db].as_str().unwrap();
        assert!(value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit()));
    }
    for input in ["executable_sha256", "adapter_revision"] {
        let value = report[input].as_str().unwrap();
        assert!(value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit()));
    }
    assert!(!report["source_files"].as_object().unwrap().is_empty());
    println!("Search/file evidence: {}", output.display());
    report
}
