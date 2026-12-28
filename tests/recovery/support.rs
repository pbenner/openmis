use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    process::{Command, Stdio},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub fn run(case: &str, fencing: bool) -> Value {
    let config = PathBuf::from(
        std::env::var("OPENMIS_FIXTURE_CONFIG")
            .expect("Recovery tests require the explicit isolated reference fixture configuration"),
    );
    assert!(
        config.is_absolute() && config.is_file(),
        "Fixture configuration must be an existing absolute path"
    );
    let run_id = format!(
        "recovery-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    let root = std::env::temp_dir().join(&run_id);
    fs::create_dir(&root).unwrap();
    let report = root.join("case.json");
    let stdout = fs::File::create(root.join("stdout.log")).unwrap();
    let stderr = fs::File::create(root.join("stderr.log")).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_xtask"));
    command
        .arg("scenario")
        .arg(if fencing {
            "stale-coordinator-and-writer-fencing"
        } else {
            "recovery"
        })
        .arg(if fencing { "--case" } else { "--fault-points" })
        .arg(case)
        .arg("--config")
        .arg(config)
        .arg("--case-report")
        .arg(&report)
        .arg("--fixture-only")
        .env("OPENMIS_RECOVERY_RUN_ID", &run_id)
        .current_dir(&root)
        .stdin(Stdio::null())
        .stdout(stdout)
        .stderr(stderr);
    let mut child = command.spawn().expect("Scenario runner must execute");
    let deadline = Instant::now() + Duration::from_secs(180);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if Instant::now() >= deadline {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!(
                "Recovery scenario exceeded its deadline; evidence retained at {}",
                root.display()
            );
        }
        std::thread::sleep(Duration::from_millis(25));
    };
    assert!(
        status.success(),
        "Scenario {case} failed; diagnostics retained at {}",
        root.display()
    );
    let metadata = fs::metadata(&report).expect("Scenario must write measured evidence");
    assert!(
        metadata.len() <= 4_194_304,
        "Scenario report must be bounded"
    );
    let value: Value = serde_json::from_slice(&fs::read(&report).unwrap()).unwrap();
    println!("Recovery evidence: {}", report.display());
    assert_eq!(value["format"], "openmis.recovery-evidence/1");
    assert_eq!(value["run_id"], run_id);
    assert_eq!(value["case"], case);
    assert_eq!(value["reference_release"], "7.0.0");
    assert_eq!(
        value["release_bundle_sha256"],
        "7e213dfa00cff20d514acd0ce2b1c4b4a9cffe944372e598df00c6b4baedd80c"
    );
    assert_eq!(value["fixture_only"], true);
    assert_eq!(value["native_schema_unchanged"], true);
    let participants = value["participants"]
        .as_array()
        .expect("Real fixture participant inventory");
    assert!(
        participants
            .iter()
            .filter(|p| p["kind"] == "postgresql")
            .count()
            >= 2
    );
    assert!(participants.iter().any(|p| p["kind"] == "posix"));
    for participant in participants {
        assert!(!participant["id"].as_str().unwrap().is_empty());
        if participant["kind"] == "postgresql" {
            assert_eq!(participant["server_major"], 18);
        }
    }
    assert_eq!(
        value["before"]["database_values"],
        serde_json::json!([0, 0])
    );
    assert_eq!(value["before"]["file_version"], "original");
    value
}
pub fn events(value: &Value) -> &[Value] {
    let events = value["events"]
        .as_array()
        .expect("Measured ordered events required");
    assert!(!events.is_empty());
    let mut previous = 0;
    for event in events {
        let sequence = event["sequence"].as_u64().unwrap();
        assert!(sequence > previous);
        previous = sequence;
    }
    events
}
pub fn immutable_decision(value: &Value, decision: &str) {
    let history = value["decisions"]
        .as_array()
        .expect("Actual decision rows required");
    assert_eq!(history.len(), 1);
    assert_eq!(history[0]["outcome"], decision);
    assert!(history[0]["epoch"].as_u64().unwrap() > 0);
    assert_eq!(value["after"]["decision"], decision);
}
pub fn finished(value: &Value, committed: bool) {
    immutable_decision(value, if committed { "commit" } else { "abort" });
    assert_eq!(
        value["after"]["database_values"],
        if committed {
            serde_json::json!([1, 1])
        } else {
            serde_json::json!([0, 0])
        }
    );
    assert_eq!(
        value["after"]["file_version"],
        if committed { "replacement" } else { "original" }
    );
    assert_eq!(value["after"]["unresolved_prepared"], serde_json::json!([]));
    assert_eq!(
        value["after"]["pending_publications"],
        serde_json::json!([])
    );
    assert_eq!(
        value["after"]["state"],
        if committed { "completed" } else { "failed" }
    );
    if committed {
        assert_eq!(value["after"]["business_execution_count"], 1);
    } else {
        assert!(value["after"]["business_execution_count"].as_u64().unwrap() <= 1);
    }
    assert_eq!(value["after"]["barrier"], "released");
}
