//! Embed fixture tooling so scenarios also work from an unrelated directory.
use crate::NativeEvidenceSettings;
use std::{
    error::Error,
    fs::{self, DirBuilder, OpenOptions},
    io::Write,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::PathBuf,
    process::Command,
};

const SOURCES: &[(&str, &str)] = &[
    (
        "compatibility_handover_faults.py",
        include_str!("../../../../compatibility_handover_faults.py"),
    ),
    (
        "compatibility_reader.py",
        include_str!("../../../../compatibility_reader.py"),
    ),
    (
        "compatibility_handover_case.py",
        include_str!("../../../../compatibility_handover_case.py"),
    ),
    (
        "compatibility_writer_probes.py",
        include_str!("../../../../compatibility_writer_probes.py"),
    ),
    (
        "compatibility_authorization.py",
        include_str!("../../../../compatibility_authorization.py"),
    ),
    (
        "compatibility_bidirectional.py",
        include_str!("../../../../compatibility_bidirectional.py"),
    ),
    (
        "compatibility_mutation_case.py",
        include_str!("../../../../compatibility_mutation_case.py"),
    ),
    (
        "compatibility_cycles.py",
        include_str!("../../../../compatibility_cycles.py"),
    ),
    (
        "compatibility_generation.py",
        include_str!("../../../../compatibility_generation.py"),
    ),
    (
        "compatibility_handover.py",
        include_str!("../../../../compatibility_handover.py"),
    ),
    (
        "compatibility_roundtrip.py",
        include_str!("../../../../compatibility_roundtrip.py"),
    ),
    (
        "compatibility_negative.py",
        include_str!("../../../../compatibility_negative.py"),
    ),
    (
        "native_null_history_probe.py",
        include_str!("../../../../native_null_history_probe.py"),
    ),
    (
        "compatibility_nullable.py",
        include_str!("../../../../compatibility_nullable.py"),
    ),
    (
        "native_fixture.py",
        include_str!("../../../../native_fixture.py"),
    ),
    (
        "native_oracle.py",
        include_str!("../../../../native_oracle.py"),
    ),
    (
        "native_validation_api.py",
        include_str!("../../../../native_validation_api.py"),
    ),
    (
        "native_assessment_profile.py",
        include_str!("../../../../native_assessment_profile.py"),
    ),
    (
        "compatibility_fixture.py",
        include_str!("../../../../compatibility_fixture.py"),
    ),
    (
        "compatibility_reference.py",
        include_str!("../../../../compatibility_reference.py"),
    ),
    (
        "compatibility_comparison.py",
        include_str!("../../../../compatibility_comparison.py"),
    ),
    (
        "compatibility_history_comparison.py",
        include_str!("../../../../compatibility_history_comparison.py"),
    ),
    (
        "compatibility_definition_comparison.py",
        include_str!("../../../../compatibility_definition_comparison.py"),
    ),
    (
        "compatibility_file_oracle.py",
        include_str!("../../../../compatibility_file_oracle.py"),
    ),
    (
        "compatibility_oracle.py",
        include_str!("../../../../compatibility_oracle.py"),
    ),
    (
        "compatibility_preservation.py",
        include_str!("../../../../compatibility_preservation.py"),
    ),
    (
        "compatibility_evidence.py",
        include_str!("../../../../compatibility_evidence.py"),
    ),
    (
        "compatibility_inspection.py",
        include_str!("../../../../compatibility_inspection.py"),
    ),
    (
        "compatibility_scenarios.py",
        include_str!("../../../../compatibility_scenarios.py"),
    ),
    (
        "profile.json",
        include_str!("../../../../../fixtures/openbis-7.0.0/compatibility-profile.patched.json"),
    ),
    (
        "patch.json",
        include_str!("../../../../../fixtures/manifests/openbis-7.0.0-null-array-history.json"),
    ),
    (
        "catalog-queries.json",
        openmis_compatibility::assessment::catalog::QUERIES_JSON,
    ),
];

fn configured(explicit: &Option<PathBuf>, variable: &str) -> Result<PathBuf, Box<dyn Error>> {
    let path = explicit
        .clone()
        .or_else(|| std::env::var_os(variable).map(PathBuf::from))
        .ok_or_else(|| format!("Explicit native input required: {variable}"))?;
    if !path.is_absolute() || !path.is_file() {
        return Err(format!("{variable} must select an absolute existing file").into());
    }
    Ok(path)
}
pub(crate) fn run(
    settings: &NativeEvidenceSettings,
    allow_native_probes: bool,
) -> Result<(), Box<dyn Error>> {
    run_with_target(settings, allow_native_probes, None)
}
pub(crate) fn run_handover(
    settings: &NativeEvidenceSettings,
    target: &str,
) -> Result<(), Box<dyn Error>> {
    run_with_target(settings, true, Some(target))
}
fn run_with_target(
    settings: &NativeEvidenceSettings,
    allow_native_probes: bool,
    target: Option<&str>,
) -> Result<(), Box<dyn Error>> {
    if !allow_native_probes && settings.case.as_deref() == Some("nullable-array-history") {
        return Err("Nullable array probes require scenario roundtrip --fixture-only".into());
    }
    let config = configured(&settings.fixture.config, "OPENMIS_FIXTURE_CONFIG")?;
    let bindings = configured(
        &settings.scenario_settings,
        "OPENMIS_COMPATIBILITY_SETTINGS",
    )?;
    let manifest = configured(&settings.manifest, "OPENMIS_FIXTURE_MANIFEST")?;
    let report = settings
        .case_report
        .as_deref()
        .ok_or("A fresh absolute --case-report is required")?;
    if !report.is_absolute() || fs::symlink_metadata(report).is_ok() {
        return Err("Case report must be a fresh absolute path".into());
    }
    let python = &settings.fixture.python;
    if !python.is_absolute() && python.components().count() != 1 {
        return Err("Python must be an absolute path or an executable name on PATH".into());
    }
    let sources = report.with_extension("sources");
    DirBuilder::new().mode(0o700).create(&sources)?;
    for (name, data) in SOURCES {
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(sources.join(name))?;
        file.write_all(data.as_bytes())?;
        file.sync_all()?;
    }
    let mut command = Command::new(python);
    command.arg(sources.join("compatibility_scenarios.py"));
    if let Some(target) = target {
        command.arg("--to").arg(target);
    }
    if allow_native_probes {
        command.arg("--allow-native-probes");
    }
    let status = command
        .arg("--config")
        .arg(config)
        .arg("--settings")
        .arg(bindings)
        .arg("--manifest")
        .arg(manifest)
        .arg("--report")
        .arg(report)
        .arg("--case")
        .arg(settings.case.as_deref().unwrap_or(if allow_native_probes {
            "bidirectional-record-roundtrip"
        } else {
            "read-only-inventory"
        }))
        .arg("--profile")
        .arg(sources.join("profile.json"))
        .arg("--patch-manifest")
        .arg(sources.join("patch.json"))
        .arg("--catalog-queries")
        .arg(sources.join("catalog-queries.json"))
        .arg("--worker")
        .arg(std::env::current_exe()?)
        .status()?;
    if !status.success() {
        return Err(
            format!("Native scenario failed ({status}); no passing receipt was issued").into(),
        );
    }
    Ok(())
}
