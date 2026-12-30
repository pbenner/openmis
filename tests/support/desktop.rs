//! Execute the packaged client; an absent display, credential service, package or
//! native reference is a failed prerequisite, never a successful parity result.
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::{Command, Stdio},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

fn nonempty(value: &Value) {
    assert!(match value {
        Value::String(v) => !v.is_empty(),
        Value::Array(v) => !v.is_empty(),
        Value::Object(v) => !v.is_empty(),
        _ => false,
    });
}
pub fn run(case: &str, client: &str) -> Value {
    assert!(matches!(client, "browser" | "desktop"));
    let settings = PathBuf::from(
        std::env::var("OPENMIS_DESKTOP_SETTINGS")
            .expect("Explicit packaged desktop fixture settings are required"),
    );
    assert!(settings.is_absolute() && settings.is_file());
    let run_id = format!(
        "desktop-{}-{}",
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
        .args(["test-ui", "--client", client, "--suite", "desktop"])
        .env("OPENMIS_DESKTOP_SETTINGS", settings)
        .env("OPENMIS_SCENARIO_CASE", case)
        .env("OPENMIS_SCENARIO_RUN_ID", &run_id)
        .env("OPENMIS_SCENARIO_REPORT", &output)
        .current_dir(&root)
        .stdin(Stdio::null())
        .stdout(fs::File::create(root.join("stdout.log")).unwrap())
        .stderr(fs::File::create(root.join("stderr.log")).unwrap())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(1800);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if Instant::now() >= deadline {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("Desktop case timed out; evidence: {}", root.display());
        }
        std::thread::sleep(Duration::from_millis(25));
    };
    assert!(
        status.success(),
        "{case}/{client} failed; evidence: {}",
        root.display()
    );
    assert!(fs::metadata(&output).unwrap().len() <= 16_777_216);
    let report: Value = serde_json::from_slice(&fs::read(&output).unwrap()).unwrap();
    assert_eq!(report["format"], "openmis.desktop-evidence/1");
    assert_eq!(report["state"], "passed");
    assert_eq!(report["source_stable"], true);
    assert_eq!(report["case"], case);
    assert_eq!(report["run_id"], run_id);
    assert_eq!(report["client"]["kind"], client);
    assert_eq!(report["client"]["implementation"], "shared-wasm-ui");
    if case == "session-and-version" {
        assert_eq!(report["client"]["fabricated_api_replies"], true);
        let faults = report["client"]["injected_protocol_faults"]
            .as_array()
            .unwrap();
        assert!(!faults.is_empty());
        for fault in faults {
            assert_eq!(fault["kind"], "unsupported_api_version");
            assert_eq!(fault["path"], "/api/v1/capabilities");
            assert_eq!(fault["original_version"], "1");
            assert_eq!(fault["delivered_version"], "999");
            assert_eq!(fault["positive_service_evidence"], false);
        }
    } else {
        assert_eq!(report["client"]["fabricated_api_replies"], false);
        assert_eq!(report["client"]["injected_protocol_faults"], json!([]));
    }
    assert_eq!(report["client"]["page_errors"], json!([]));
    assert_eq!(report["client"]["unexpected_external_requests"], json!([]));
    nonempty(&report["client"]["actions"]);
    nonempty(&report["client"]["runtime"]);
    nonempty(&report["observations"]);
    nonempty(&report["evidence_files"]);
    for field in ["ui_sha256", "scenario_sha256"] {
        let value = report["build"][field].as_str().unwrap();
        assert!(value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit()));
    }
    if client == "desktop" {
        assert_eq!(report["client"]["engine"], "WebKitGTK");
        assert_eq!(report["client"]["packaged_application"], true);
        assert_eq!(report["client"]["browser_substitute"], false);
        assert!(matches!(
            report["client"]["package_format"].as_str(),
            Some("deb" | "appimage")
        ));
        nonempty(&report["client"]["executable_sha256"]);
        nonempty(&report["environment"]["distribution"]);
        assert!(matches!(
            report["environment"]["display"].as_str(),
            Some("x11" | "wayland")
        ));
    }
    assert_eq!(report["compatibility_certified"], false);
    println!("Desktop evidence: {}", output.display());
    report
}
pub fn parity(case: &str) -> Value {
    let browser = run(case, "browser");
    let desktop = run(case, "desktop");
    assert_eq!(browser["build"]["ui_sha256"], desktop["build"]["ui_sha256"]);
    assert_eq!(
        browser["build"]["scenario_sha256"],
        desktop["build"]["scenario_sha256"]
    );
    assert_eq!(browser["semantic_outcome"], desktop["semantic_outcome"]);
    nonempty(&desktop["semantic_outcome"]);
    desktop
}
