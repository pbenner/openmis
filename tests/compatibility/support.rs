use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    process::{Command, Stdio},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub fn run(case: &str, command: &[&str]) -> Value {
    let manifest = PathBuf::from(
        std::env::var("OPENMIS_FIXTURE_MANIFEST").expect("Explicit native manifest required"),
    );
    let reference = super::reference::reference_manifest().unwrap();
    assert_eq!(reference["seed_state"], "complete");
    let config = PathBuf::from(
        std::env::var("OPENMIS_FIXTURE_CONFIG")
            .expect("Explicit isolated fixture configuration required"),
    );
    assert!(config.is_absolute() && config.is_file());
    let run_id = format!(
        "compatibility-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    let root = std::env::temp_dir().join(&run_id);
    fs::create_dir(&root).unwrap();
    let report = root.join("case.json");
    let mut child = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(command)
        .args(["--target", "openbis-7.0.0", "--case", case])
        .arg("--config")
        .arg(config)
        .arg("--manifest")
        .arg(&manifest)
        .arg("--case-report")
        .arg(&report)
        .env("OPENMIS_COMPATIBILITY_RUN_ID", &run_id)
        .current_dir(&root)
        .stdin(Stdio::null())
        .stdout(fs::File::create(root.join("stdout.log")).unwrap())
        .stderr(fs::File::create(root.join("stderr.log")).unwrap())
        .spawn()
        .expect("Native scenario runner must execute");
    let deadline = Instant::now() + Duration::from_secs(600);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if Instant::now() >= deadline {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!(
                "Native scenario deadline exceeded; evidence: {}",
                root.display()
            );
        }
        std::thread::sleep(Duration::from_millis(25));
    };
    assert!(
        status.success(),
        "Native scenario {case} failed; evidence: {}",
        root.display()
    );
    assert!(
        fs::metadata(&report)
            .expect("Measured report required")
            .len()
            <= 16_777_216
    );
    let report: Value = serde_json::from_slice(&fs::read(report).unwrap()).unwrap();
    assert_eq!(report["format"], "openmis.native-compatibility-evidence/1");
    assert_eq!(report["case"], case);
    assert_eq!(report["run_id"], run_id);
    assert_eq!(report["reference_release"], "7.0.0");
    assert_eq!(
        report["release_bundle_sha256"],
        super::reference::REFERENCE_RELEASE_SHA256
    );
    assert_eq!(report["fixture_only"], true);
    assert_eq!(report["oracle"]["origin"], "native-as-dss-afs");
    assert_eq!(
        report["oracle"]["seed_sha256"],
        reference["evidence_sha256"]["seed-progress.json"]
    );
    digest(&report["oracle"]["seed_sha256"]);
    assert!(!report["adapter_revision"].as_str().unwrap().is_empty());
    unchanged(&report, "schema");
    println!(
        "Native compatibility evidence: {}",
        root.join("case.json").display()
    );
    report
}

pub fn digest(value: &Value) {
    let digest = value.as_str().expect("Measured SHA-256 required");
    assert!(
        digest.len() == 64
            && digest
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    );
}

pub fn nonempty(value: &Value) {
    assert!(
        match value {
            Value::Array(values) => !values.is_empty(),
            Value::Object(values) => !values.is_empty(),
            _ => false,
        },
        "Nonempty measured inventory required"
    );
}

pub fn unchanged(report: &Value, field: &str) {
    let before = &report["before"][field];
    let after = &report["after"][field];
    nonempty(before);
    assert_eq!(before, after, "Unexpected persistent change to {field}");
    if field == "schema" {
        for database in ["openbis_prod", "messages_prod", "pathinfo_prod"] {
            digest(&before[database]);
        }
    }
}

pub fn comparison(report: &Value, name: &str) {
    let item = &report["comparisons"][name];
    assert_eq!(item["native_origin"], "native-api");
    assert_eq!(item["openmis_origin"], "rust-adapter");
    nonempty(&item["native"]);
    assert_eq!(
        item["native"], item["openmis"],
        "Native differential mismatch: {name}"
    );
}
