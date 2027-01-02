//! Process boundary: select explicit sources, assemble dependencies, then admit work.
use clap::{Args, Parser, Subcommand};
use openmis_server::config::{ConfigInput, Deployment, ProcessRole};
use std::{collections::BTreeMap, path::PathBuf, process::ExitCode};

#[derive(Parser)]
#[command(name = "openmis-server", version)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}
#[derive(Subcommand)]
enum Command {
    Serve(Settings),
    Worker(Settings),
    Standalone {
        #[command(subcommand)]
        command: StandaloneCommand,
    },
    Config {
        #[command(subcommand)]
        command: ConfigCommand,
    },
}
#[derive(Subcommand)]
enum StandaloneCommand {
    EnrollAdmin(Settings),
}
#[derive(Subcommand)]
enum ConfigCommand {
    Check(Settings),
}
#[derive(Args)]
struct Settings {
    #[arg(long)]
    config: Option<PathBuf>,
    #[arg(long)]
    base: Option<PathBuf>,
    #[arg(long = "set", value_name = "KEY=VALUE")]
    overrides: Vec<String>,
}
impl Settings {
    fn input(self) -> Result<ConfigInput, String> {
        let file = self
            .config
            .map(|path| {
                if path.is_absolute() {
                    Ok(path)
                } else {
                    std::env::current_dir()
                        .map(|base| base.join(path))
                        .map_err(|_| "Cannot resolve selected configuration file".to_owned())
                }
            })
            .transpose()?;
        let mut overrides = BTreeMap::new();
        for entry in self.overrides {
            let (key, value) = entry
                .split_once('=')
                .ok_or("Configuration option requires KEY=VALUE")?;
            if overrides.insert(key.into(), value.into()).is_some() {
                return Err("Duplicate configuration option".into());
            }
        }
        Ok(ConfigInput {
            file,
            base: self.base,
            environment: std::env::vars().collect(),
            overrides,
        })
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    let (role, settings) = match cli.command {
        Command::Standalone {
            command: StandaloneCommand::EnrollAdmin(s),
        } => (ProcessRole::Enroll, s),
        Command::Serve(s) => (ProcessRole::Serve, s),
        Command::Worker(s) => (ProcessRole::Worker, s),
        Command::Config {
            command: ConfigCommand::Check(s),
        } => (ProcessRole::Check, s),
    };
    let input = match settings.input() {
        Ok(input) => input,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    let config = match Deployment::load_for(role, input) {
        Ok(config) => config,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    if role == ProcessRole::Check {
        println!(
            "{}",
            serde_json::to_string_pretty(&config.redacted_json())
                .expect("serializable configuration")
        );
        return ExitCode::SUCCESS;
    }
    let config = match config {
        Deployment::Openbis(config) => *config,
        Deployment::Standalone(config) => {
            return match openmis_server::runtime::standalone::run(role, *config).await {
                Ok(()) => ExitCode::SUCCESS,
                Err(code) => {
                    let action = match code {
                        "restore_required" => "restore the original installation from backup",
                        "expected_installation_id_required" | "installation_id_mismatch" => {
                            "verify the saved installation ID"
                        }
                        "inspection_required" | "unexpected_store" | "reservation_conflict" => {
                            "inspect ownership and the setup reservation before retrying"
                        }
                        "initialization_busy" | "not_ready" => {
                            "wait for the server to finish initialization and retry"
                        }
                        "setup_credentials_required"
                        | "research_owner_required"
                        | "control_owner_required"
                        | "permission_denied" => "check setup phase credentials and grants",
                        _ => "inspect configuration, connectivity and store identity",
                    };
                    let phase = match code {
                        "control_initialization_failed" | "control_owner_required" => {
                            "control setup"
                        }
                        "research_initialization_failed" | "research_owner_required" => {
                            "research setup"
                        }
                        "initialization_busy" | "reservation_conflict" | "inspection_required" => {
                            "reservation inspection"
                        }
                        "database_missing"
                        | "database_timeout"
                        | "database_unreachable"
                        | "authentication_failed" => "database connection",
                        "binding_create_failed"
                        | "binding_write_failed"
                        | "binding_cleanup_failed" => "binding publication",
                        _ => "installation verification",
                    };
                    eprintln!("Standalone startup failed during {phase} ({code}). {action}.");
                    ExitCode::FAILURE
                }
            };
        }
    };
    if let Err(code) = openmis_server::runtime::tracing(&config) {
        eprintln!("Startup failed: {code}");
        return ExitCode::FAILURE;
    }
    match openmis_server::runtime::run(role, config).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(code) => {
            tracing::error!(target: "openmis_server", code, "startup_or_service_failed");
            ExitCode::FAILURE
        }
    }
}
