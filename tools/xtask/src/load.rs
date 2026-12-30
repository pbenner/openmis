//! Explicit load plans and execution bindings; describing a plan is not acceptance.
use clap::{Args, ValueEnum};
use serde_json::{Value, json};
use std::{num::NonZeroUsize, path::PathBuf, process::Command};

const PROFILES: &str = include_str!("../../../fixtures/manifests/load-profiles.json");

#[derive(Clone, Debug, ValueEnum)]
pub enum Profile {
    Baseline,
    Scaled,
}
impl Profile {
    fn name(&self) -> &'static str {
        match self {
            Self::Baseline => "baseline",
            Self::Scaled => "scaled",
        }
    }
}

#[derive(Debug, Args)]
pub struct Options {
    #[arg(long, value_enum)]
    profile: Profile,
    #[arg(long, default_value = "1")]
    api_replicas: NonZeroUsize,
    #[arg(long)]
    terminate_one_replica: bool,
    /// A separately prepared cold-cache run, without the warmup phase.
    #[arg(long)]
    cold_cache: bool,
    /// Print the exact workload plan without running or claiming measurements.
    #[arg(long)]
    describe: bool,
    #[arg(long)]
    settings: Option<PathBuf>,
    #[arg(long)]
    report: Option<PathBuf>,
    #[arg(long)]
    root: Option<PathBuf>,
}

fn plan(options: &Options) -> Result<Value, String> {
    let source: Value =
        serde_json::from_str(PROFILES).map_err(|_| "Invalid built-in load profiles")?;
    let mut value = source["profiles"][options.profile.name()].clone();
    if value["api_replicas"].as_u64() != Some(options.api_replicas.get() as u64) {
        return Err(
            "The baseline profile requires one API; the scaled profile requires four APIs".into(),
        );
    }
    if options.terminate_one_replica && !matches!(options.profile, Profile::Scaled) {
        return Err("Replica loss requires the scaled four-API profile".into());
    }
    for key in [
        "measurement_seconds",
        "mix_percent",
        "latency_targets_ms",
        "required_success_within_target_percent",
        "transfer_bytes",
        "max_stream_payload_bytes",
    ] {
        value[key] = source[key].clone();
    }
    value["format"] = json!("openmis.load-plan/1");
    value["profile"] = json!(options.profile.name());
    value["state"] = json!("planned");
    value["measurement_performed"] = json!(false);
    value["cache_state"] = json!(if options.cold_cache { "cold" } else { "warm" });
    value["warmup_seconds"] = if options.cold_cache {
        json!(0)
    } else {
        source["warmup_seconds"].clone()
    };
    value["terminate_replica_at_measurement_second"] = if options.terminate_one_replica {
        json!(600)
    } else {
        Value::Null
    };
    Ok(value)
}

pub fn run(options: &Options) -> Result<(), String> {
    let plan = plan(options)?;
    if options.describe {
        println!(
            "{}",
            serde_json::to_string_pretty(&plan).map_err(|_| "Cannot encode load plan")?
        );
        return Ok(());
    }
    let path = options
        .settings
        .clone()
        .or_else(|| std::env::var_os("OPENMIS_LOAD_SETTINGS").map(PathBuf::from))
        .ok_or("Explicit private --settings or OPENMIS_LOAD_SETTINGS is required")?;
    if !path.is_absolute() {
        return Err("Load fixture settings must be an absolute path".into());
    }
    let settings: Value = serde_json::from_str(&crate::fencing::private_text(&path, 1_048_576)?)
        .map_err(|_| "Invalid private load settings")?;
    if settings["format"] != "openmis.load-fixture/1" || settings["fixture_only"] != true {
        return Err("Explicit isolated native load-fixture settings are required".into());
    }
    let python = settings["python"]
        .as_str()
        .ok_or("Explicit load Python interpreter required")?;
    if !std::path::Path::new(python).is_absolute() || !std::path::Path::new(python).is_file() {
        return Err("Load Python interpreter must be an absolute existing file".into());
    }
    let report = options
        .report
        .clone()
        .or_else(|| settings["report"].as_str().map(PathBuf::from))
        .ok_or("Explicit fresh load --report or report setting required")?;
    if !report.is_absolute() || report.exists() || report.is_symlink() {
        return Err("Load report must be a fresh absolute path".into());
    }
    let root = crate::workspace_root(options.root.as_deref())?;
    let status = Command::new(python)
        .arg(root.join("tools/load_workload.py"))
        .arg("--profiles")
        .arg(root.join("fixtures/manifests/load-profiles.json"))
        .arg("--plan")
        .arg(serde_json::to_string(&plan).map_err(|_| "Cannot encode load plan")?)
        .arg("--settings")
        .arg(path)
        .arg("--report")
        .arg(report)
        .stdin(std::process::Stdio::null())
        .status()
        .map_err(|_| "Load executor could not start")?;
    if status.success() {
        Ok(())
    } else {
        Err("Load measurement failed; inspect retained evidence. No performance acceptance is claimed".into())
    }
}
