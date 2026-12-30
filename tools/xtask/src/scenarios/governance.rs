//! Measured governance harness. Controlled source fixtures never stand for actual
//! maintainer approval; native acceptance must use a physically fenced generation.
mod assessment;
mod collaboration_crash;
mod collaboration_faults;
mod collaboration_probe;
mod file_crash;
mod files;
mod guidance_fault;
mod identity_provider;
mod load_metrics;
mod load_sessions;
mod load_worker;
mod permission_fault;
mod records;
mod recovery;
mod search_probe;
mod search_projection;
mod server;
mod services;
mod settings;
mod source;
mod worker;
use std::path::Path;
pub(crate) fn run(scenario: &str, bundle: Option<&Path>) -> Result<(), String> {
    let path = std::env::var_os("OPENMIS_GOVERNANCE_SETTINGS")
        .map(std::path::PathBuf::from)
        .ok_or("Explicit private OPENMIS_GOVERNANCE_SETTINGS required")?;
    if !path.is_absolute() {
        return Err("Absolute governance scenario settings required".into());
    }
    let config: serde_json::Value =
        serde_json::from_str(&crate::fencing::private_text(&path, 1_048_576)?)
            .map_err(|_| "Invalid governance scenario settings")?;
    let python = config["python"]
        .as_str()
        .ok_or("Explicit Python interpreter required")?;
    if !Path::new(python).is_absolute() {
        return Err("Absolute Python interpreter required".into());
    }
    let root = crate::workspace_root(None)?;
    let mut command = std::process::Command::new(python);
    command
        .arg(root.join("tools/governance_scenarios.py"))
        .arg("--settings")
        .arg(path)
        .arg("--scenario")
        .arg(scenario)
        .stdin(std::process::Stdio::null());
    if let Some(bundle) = bundle {
        command.arg("--bundle").arg(bundle);
    }
    if command
        .status()
        .map_err(|_| "Governance scenario executor unavailable")?
        .success()
    {
        Ok(())
    } else {
        Err("Governance scenario failed; no acceptance claimed".into())
    }
}
pub(crate) fn worker(path: &Path) -> Result<(), String> {
    let (settings, base) = settings::Settings::load(path)?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|_| "Cannot start governance fixture runtime")?;
    runtime.block_on(async {
        match &settings.action {
            settings::Action::CollaborationNativeFault { connection, fault } => {
                let observed =
                    collaboration_faults::run(&settings.core, connection, fault, &base).await?;
                println!("{observed}");
                Ok(())
            }
            settings::Action::CollaborationProbe { .. } => {
                let observed = collaboration_probe::run(&settings, &base).await?;
                println!("{observed}");
                Ok(())
            }
            settings::Action::SearchProjection { .. } => {
                let observed = search_projection::run(&settings, &base).await?;
                println!("{observed}");
                Ok(())
            }
            settings::Action::SearchForeignCursor { .. } => {
                let observed = search_probe::foreign_cursor(&settings, &base).await?;
                println!("{observed}");
                Ok(())
            }
            settings::Action::SearchEvaluate { .. } => {
                let observed = search_probe::evaluate(&settings, &base).await?;
                println!("{observed}");
                Ok(())
            }
            settings::Action::GuidanceFault { .. } => guidance_fault::run(&settings, &base).await,
            settings::Action::PermissionFault { .. } => {
                permission_fault::run(&settings, &base).await
            }
            settings::Action::Serve { .. } => server::serve(&settings, &base).await,
            settings::Action::LoadDispatch { .. } => load_worker::run(&settings, &base).await,
            settings::Action::FileMaintenance { .. } => {
                let result = files::maintenance(&settings, &base).await?;
                println!(
                    "{}",
                    serde_json::to_string(&result)
                        .map_err(|_| "Cannot encode file maintenance observation")?
                );
                Ok(())
            }
            settings::Action::Recover { .. } => {
                let result = recovery::run(&settings, &base).await?;
                println!(
                    "{}",
                    serde_json::to_string(&result)
                        .map_err(|_| "Cannot encode recovery observation")?
                );
                Ok(())
            }
            settings::Action::Dispatch { .. } => {
                let result = worker::dispatch(&settings, &base).await?;
                println!(
                    "{}",
                    serde_json::to_string(&result)
                        .map_err(|_| "Cannot encode dispatch observation")?
                );
                Ok(())
            }
        }
    })
}
