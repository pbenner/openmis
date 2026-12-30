//! Aggregate existing evidence; incomplete release gates fail unless explicitly requested.

use clap::Args;
use std::{path::PathBuf, process::Command};

#[derive(Debug, Args)]
pub struct Options {
    /// Fresh absolute JSON report; existing evidence is never overwritten.
    #[arg(long)]
    output: PathBuf,
    #[arg(long)]
    root: Option<PathBuf>,
    /// Interpreter in the locked tool environment (PATH lookup is explicit).
    #[arg(long, default_value = "python3")]
    python: PathBuf,
    /// Write a readiness report successfully even when required gates are unrun/failed.
    #[arg(long)]
    allow_incomplete: bool,
}

pub fn run(options: &Options) -> Result<(), String> {
    if !options.output.is_absolute() || options.output.exists() || options.output.is_symlink() {
        return Err("Acceptance output must be a fresh absolute report path".into());
    }
    let root = crate::workspace_root(options.root.as_deref())?;
    let mut command = Command::new(&options.python);
    command
        .arg(root.join("tools/acceptance_evidence.py"))
        .arg("--root")
        .arg(&root)
        .arg("--output")
        .arg(&options.output)
        .stdin(std::process::Stdio::null());
    if !options.allow_incomplete {
        command.arg("--require-complete");
    }
    let status = command
        .status()
        .map_err(|_| "Acceptance evidence interpreter could not start")?;
    if !status.success() {
        return Err("Acceptance remains incomplete or failed; inspect retained report. No profile was published".into());
    }
    let report: serde_json::Value = serde_json::from_slice(
        &std::fs::read(&options.output).map_err(|_| "Acceptance executor produced no report")?,
    )
    .map_err(|_| "Invalid acceptance report")?;
    if report["format"] != "openmis.acceptance-report/1"
        || (!options.allow_incomplete && report["complete"] != true)
    {
        return Err("Acceptance executor did not provide the requested result".into());
    }
    Ok(())
}
