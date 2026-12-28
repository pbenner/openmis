//! Process boundary: select explicit sources, assemble dependencies, then admit work.
use clap::{Args, Parser, Subcommand};
use openmis_server::config::{Config, ConfigInput, ProcessRole};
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
    Config {
        #[command(subcommand)]
        command: ConfigCommand,
    },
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
    let config = match Config::load_for(role, input) {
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
