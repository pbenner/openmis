//! Measured US5 scenarios. Missing native execution never counts as a pass.
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::{Command, Stdio},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub fn nonempty(value: &Value) {
    assert!(match value {
        Value::Array(values) => !values.is_empty(),
        Value::Object(values) => !values.is_empty(),
        Value::String(value) => !value.is_empty(),
        _ => false,
    });
}
pub fn comparison(value: &Value) {
    assert_eq!(value["native_origin"], "native-api");
    assert_eq!(value["openmis_origin"], "public-http");
    nonempty(&value["native"]);
    assert_eq!(value["native"], value["openmis"]);
}
#[allow(dead_code)]
pub fn trash_comparison(value: &Value) {
    assert_eq!(value["native_origin"], "native-sql");
    assert_eq!(value["openmis_origin"], "public-http");
    nonempty(&value["reason"]);
    nonempty(&value["native"]);
    assert_eq!(value["native"], value["openmis"]);
}
pub fn unchanged(value: &Value) {
    nonempty(&value["before"]);
    assert_eq!(value["before"], value["after"]);
}
pub fn run(case: &str, client: Option<&str>) -> Value {
    let settings = PathBuf::from(
        std::env::var("OPENMIS_COLLABORATION_SETTINGS")
            .expect("Explicit private collaboration fixture settings are required"),
    );
    assert!(settings.is_absolute() && settings.is_file());
    let bindings: Value = serde_json::from_slice(&fs::read(&settings).unwrap()).unwrap();
    let executable = PathBuf::from(
        bindings["executable"]
            .as_str()
            .expect("Explicit fixture executable required"),
    );
    assert!(executable.is_absolute() && executable.is_file());
    let run_id = format!(
        "collaboration-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    let root = std::env::temp_dir().join(&run_id);
    fs::create_dir(&root).unwrap();
    let output = root.join("case.json");
    let mut command = Command::new(executable);
    if let Some(client) = client {
        assert!(matches!(client, "browser" | "desktop"));
        command.args(["test-ui", "--client", client, "--suite", "collaboration"]);
    } else {
        command.args(["scenario", "collaboration", "--fixture-only"]);
    }
    let mut child = command
        .env("OPENMIS_COLLABORATION_SETTINGS", settings)
        .env("OPENMIS_SCENARIO_CASE", case)
        .env("OPENMIS_SCENARIO_RUN_ID", &run_id)
        .env("OPENMIS_SCENARIO_REPORT", &output)
        .current_dir(&root)
        .stdin(Stdio::null())
        .stdout(fs::File::create(root.join("stdout.log")).unwrap())
        .stderr(fs::File::create(root.join("stderr.log")).unwrap())
        .spawn()
        .expect("The collaboration scenario executable must run");
    let deadline = Instant::now() + Duration::from_secs(1800);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if Instant::now() >= deadline {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!(
                "Collaboration scenario timed out; evidence: {}",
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
    assert!(fs::metadata(&output).unwrap().len() <= 16_777_216);
    let report: Value = serde_json::from_slice(&fs::read(&output).unwrap()).unwrap();
    assert_eq!(report["format"], "openmis.collaboration-evidence/1");
    assert_eq!(report["state"], "passed");
    assert_eq!(report["case"], case);
    assert_eq!(report["run_id"], run_id);
    assert_eq!(report["fixture_only"], true);
    assert_eq!(report["compatibility_certified"], false);
    assert_eq!(
        report["reference"]["patch_id"],
        "openbis-7.0.0-openmis-null-array-history-1"
    );
    for db in ["openbis_prod", "messages_prod", "pathinfo_prod"] {
        let before = report["before"]["schema"][db].as_str().unwrap();
        assert!(before.len() == 64 && before.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_eq!(before, report["after"]["schema"][db].as_str().unwrap());
    }
    for field in ["executable_sha256", "adapter_revision"] {
        let value = report[field].as_str().unwrap();
        assert!(value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit()));
    }
    nonempty(&report["source_files"]);
    nonempty(&report["transitions"]);
    for field in ["unrelated_records", "unrelated_history", "committed_files"] {
        unchanged(&report["preservation"][field]);
    }
    assert_eq!(report["unresolved_participants"], json!([]));
    if let Some(client) = client {
        assert_eq!(report["client"]["kind"], client);
        assert_eq!(report["client"]["implementation"], "shared-wasm-ui");
        nonempty(&report["client"]["version"]);
        nonempty(&report["client"]["actions"]);
        assert_eq!(report["client"]["fabricated_api_replies"], false);
        assert_eq!(report["client"]["page_errors"], json!([]));
        assert_eq!(report["client"]["unexpected_external_requests"], json!([]));
    }
    println!("Collaboration evidence: {}", output.display());
    report
}
