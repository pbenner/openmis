//! Typed development interfaces. Unimplemented work must never report acceptance success.

use clap::{Parser, Subcommand, ValueEnum};
use std::{path::PathBuf, process::ExitCode};

mod acceptance;
mod architecture;
mod catalog;
mod contracts;
mod desktop;
mod fencing;
mod fixture;
mod handover;
mod load;
mod native_oracle;
mod recovery_fixture;
mod recovery_worker;
mod scenarios;
mod ui;

fn workspace_root(explicit: Option<&std::path::Path>) -> Result<PathBuf, String> {
    if let Some(root) = explicit {
        return root
            .canonicalize()
            .map_err(|e| format!("Workspace root: {e}"));
    }
    let executable = std::env::current_exe().map_err(|e| e.to_string())?;
    executable
        .ancestors()
        .find(|p| {
            p.join("Cargo.toml").is_file()
                && p.join("specs/001-openmis-foundation/contracts/openapi.json")
                    .is_file()
        })
        .map(std::path::Path::to_path_buf)
        .ok_or_else(|| "Tool requires a checkout; supply --root explicitly".into())
}

#[derive(Debug, Parser)]
#[command(
    name = "xtask",
    version,
    about = "OpenMIS build and acceptance tooling"
)]
struct Cli {
    #[command(subcommand)]
    command: Task,
}

#[derive(Debug, Subcommand)]
enum Task {
    /// Internal isolated governance service/participant harness.
    #[command(hide = true)]
    GovernanceWorker {
        #[arg(long)]
        settings: PathBuf,
    },
    /// Package and inspect trusted metadata catalog resources.
    Catalog {
        #[command(subcommand)]
        command: catalog::Command,
    },
    /// Internal measured fixture adapter; never a public server endpoint.
    #[command(hide = true)]
    CompatibilityWorker {
        #[arg(long)]
        settings: PathBuf,
        #[arg(long)]
        action: String,
    },
    /// Internal disposable fixture process; never an application API.
    #[command(hide = true)]
    RecoveryWorker {
        #[arg(long)]
        config: PathBuf,
        #[arg(long)]
        action: String,
    },
    /// Retire an explicitly configured OpenMIS generation as an installation operator.
    Fence {
        #[arg(long)]
        config: PathBuf,
    },
    /// Check first-party dependency boundaries and reviewed deployment constants.
    Architecture {
        #[command(subcommand)]
        command: ArchitectureCommand,
    },
    /// Prepare, inspect, or seed the isolated native reference.
    Fixture {
        #[command(subcommand)]
        command: FixtureCommand,
    },
    /// Validate public contracts and implementation coverage.
    Contract {
        #[command(subcommand)]
        command: ContractCommand,
    },
    /// Build shared browser assets.
    Ui {
        #[command(subcommand)]
        command: BuildCommand,
    },
    /// Build installable Linux desktop packages.
    Desktop {
        #[command(subcommand)]
        command: DesktopCommand,
    },
    /// Run shared graphical workflow scenarios.
    TestUi {
        #[arg(long, value_enum)]
        client: GraphicalClient,
        #[arg(long)]
        suite: String,
        #[arg(long)]
        settings: Option<PathBuf>,
        #[arg(long)]
        environment: Option<String>,
        #[arg(long)]
        case: Option<String>,
        #[arg(long)]
        report: Option<PathBuf>,
    },
    /// Coordinate a verified application-family handover in a test fixture.
    Handover {
        /// Private local operator configuration, separate from reference inputs.
        #[arg(long)]
        operator_config: Option<PathBuf>,
        #[arg(long, value_enum)]
        target: Target,
        #[arg(long, value_enum)]
        to: Family,
        #[arg(long, required = true)]
        fixture_only: bool,
        #[command(flatten)]
        evidence: NativeEvidenceSettings,
    },
    /// Execute an acceptance scenario with explicit dependencies.
    Scenario {
        #[command(subcommand)]
        scenario: Scenario,
    },
    /// Measure the documented interaction and replica-loss workload.
    Load(load::Options),
    /// Aggregate actual measured acceptance evidence.
    AcceptanceReport(acceptance::Options),
}

#[derive(Debug, Subcommand)]
enum FixtureCommand {
    Prepare {
        #[arg(long, value_enum)]
        target: Target,
        #[command(flatten)]
        settings: FixtureSettings,
    },
    Inspect {
        #[arg(long, required = true)]
        all: bool,
        #[command(flatten)]
        settings: FixtureSettings,
    },
    Seed {
        #[arg(long, value_enum)]
        target: Target,
        #[arg(long)]
        profile: String,
        #[command(flatten)]
        settings: FixtureSettings,
    },
    VerifyReadOnly {
        #[arg(long, value_enum)]
        target: Target,
        #[command(flatten)]
        evidence: NativeEvidenceSettings,
    },
}

#[derive(Debug, clap::Args)]
struct FixtureSettings {
    /// Absolute JSON configuration path; otherwise OPENMIS_FIXTURE_CONFIG is required.
    #[arg(long)]
    config: Option<PathBuf>,
    /// Python 3.11+ interpreter for native-reference tooling (resolved through PATH by default).
    #[arg(long, default_value = "python3")]
    python: PathBuf,
}

/// Explicit inputs for measured US1 fixture scenarios.
#[derive(Debug, clap::Args)]
struct NativeEvidenceSettings {
    #[command(flatten)]
    fixture: FixtureSettings,
    #[arg(long)]
    manifest: Option<PathBuf>,
    #[arg(long)]
    case: Option<String>,
    #[arg(long)]
    case_report: Option<PathBuf>,
    /// Private native/control read bindings; otherwise OPENMIS_COMPATIBILITY_SETTINGS.
    #[arg(long)]
    scenario_settings: Option<PathBuf>,
}

#[derive(Debug, Subcommand)]
enum ContractCommand {
    Validate {
        #[arg(long)]
        root: Option<PathBuf>,
        /// schemas, foundation, US1–US7, or full. Story checks are not release acceptance.
        #[arg(long, default_value = "full")]
        scope: String,
    },
}

#[derive(Debug, Subcommand)]
enum ArchitectureCommand {
    Check {
        #[arg(long)]
        root: Option<PathBuf>,
    },
}

#[derive(Debug, Subcommand)]
enum BuildCommand {
    Build,
}

#[derive(Debug, Subcommand)]
enum DesktopCommand {
    Build {
        #[arg(long, value_enum)]
        format: PackageFormat,
        #[arg(long)]
        root: PathBuf,
        #[arg(long)]
        output: PathBuf,
        #[arg(long)]
        ui_bundle: PathBuf,
        #[arg(long)]
        build_directory: PathBuf,
        #[arg(long)]
        tauri: PathBuf,
        #[arg(long)]
        appimage_runtime: Option<PathBuf>,
        #[arg(long, default_value = "python3")]
        python: PathBuf,
    },
}

#[derive(Debug, Subcommand)]
enum Scenario {
    Collaboration {
        #[arg(long, required = true)]
        fixture_only: bool,
    },
    SuppliedSchemaCatalog {
        #[arg(long)]
        bundle: PathBuf,
    },
    ProcessComposition,
    SchemaProposalReview,
    SchemaReviewBypassAndRevisionChange,
    ApprovedSchemaUpdateAndConflicts,
    SecondSchemaProvider,
    Roundtrip {
        #[arg(long, value_enum)]
        target: Target,
        #[command(flatten)]
        evidence: NativeEvidenceSettings,
        #[arg(long)]
        fixture_only: bool,
    },
    Files {
        #[arg(long)]
        size: String,
        #[arg(long)]
        include_afs_lifecycle: bool,
    },
    SdkParity {
        #[arg(long, value_delimiter = ',', required = true)]
        clients: Vec<SdkClient>,
    },
    Recovery {
        #[arg(long)]
        fault_points: String,
        /// Explicit native public-API fixture; omit for the older coordinator-only suite.
        #[arg(long, conflicts_with = "config")]
        public_settings: Option<PathBuf>,
        #[command(flatten)]
        settings: FixtureSettings,
        #[arg(long)]
        case_report: Option<PathBuf>,
        #[arg(long, required = true)]
        fixture_only: bool,
    },
    StaleCoordinatorAndWriterFencing {
        #[arg(long, conflicts_with = "config")]
        public_settings: Option<PathBuf>,
        #[command(flatten)]
        settings: FixtureSettings,
        #[arg(long)]
        case_report: Option<PathBuf>,
        #[arg(long)]
        case: Option<String>,
        #[arg(long, required = true)]
        fixture_only: bool,
    },
}

#[derive(Clone, Debug, ValueEnum)]
enum Target {
    #[value(name = "openbis-7.0.0")]
    Openbis700,
}

#[derive(Clone, Debug, ValueEnum)]
enum Family {
    Openmis,
    Legacy,
}

#[derive(Clone, Debug, ValueEnum)]
enum PackageFormat {
    Deb,
    Appimage,
}

#[derive(Clone, Debug, ValueEnum)]
enum GraphicalClient {
    Browser,
    Desktop,
}

#[derive(Clone, Debug, ValueEnum)]
enum SdkClient {
    RustAsync,
    RustBlocking,
    PythonSync,
    PythonAsync,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    if let Task::Fixture {
        command: FixtureCommand::VerifyReadOnly { evidence, .. },
    } = &cli.command
    {
        return match scenarios::compatibility::run(evidence, false) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("Native compatibility: {error}");
                ExitCode::from(1)
            }
        };
    }
    if let Task::Scenario {
        scenario:
            Scenario::Roundtrip {
                evidence,
                fixture_only,
                ..
            },
    } = &cli.command
    {
        if !fixture_only {
            eprintln!("Native roundtrip requires --fixture-only");
            return ExitCode::from(1);
        }
        return match scenarios::compatibility::run(evidence, true) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("Native roundtrip: {error}");
                ExitCode::from(1)
            }
        };
    }
    if let Task::CompatibilityWorker { settings, action } = &cli.command {
        return match scenarios::compatibility::worker(settings, action) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("Native fixture worker: {error}");
                ExitCode::from(1)
            }
        };
    }
    if let Task::Handover {
        operator_config,
        to,
        evidence,
        ..
    } = &cli.command
    {
        if operator_config.is_none() && evidence.case.is_some() {
            let target = match to {
                Family::Openmis => "openmis",
                Family::Legacy => "legacy",
            };
            return match scenarios::compatibility::run_handover(evidence, target) {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) => {
                    eprintln!("Native handover: {error}");
                    ExitCode::from(1)
                }
            };
        }
        let target = match to {
            Family::Openmis => openmis_coordination::handover::Family::Openmis,
            Family::Legacy => openmis_coordination::handover::Family::Openbis,
        };
        let result = operator_config
            .as_deref()
            .ok_or_else(|| {
                "Handover requires --operator-config with explicit private fixture bindings"
                    .to_owned()
            })
            .and_then(|path| handover::run(path, target));
        return match result {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("Handover: {error}");
                ExitCode::from(1)
            }
        };
    }
    if let Task::RecoveryWorker { config, action } = &cli.command {
        return match recovery_worker::run(config, action) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("Recovery fixture worker: {error}");
                ExitCode::from(1)
            }
        };
    }
    let recovery = match &cli.command {
        Task::Scenario {
            scenario:
                Scenario::Recovery {
                    fault_points,
                    public_settings,
                    settings,
                    case_report,
                    ..
                },
        } => Some((
            fault_points.as_str(),
            settings,
            case_report,
            public_settings,
        )),
        Task::Scenario {
            scenario:
                Scenario::StaleCoordinatorAndWriterFencing {
                    public_settings,
                    case,
                    settings,
                    case_report,
                    ..
                },
        } => Some((
            case.as_deref().unwrap_or("stale-live-owner"),
            settings,
            case_report,
            public_settings,
        )),
        _ => None,
    };
    if let Some((case, settings, report, public_settings)) = recovery {
        if let Some(public_settings) = public_settings {
            return match scenarios::recovery::run(public_settings, case, report.as_deref()) {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) => {
                    eprintln!("{error}");
                    ExitCode::from(1)
                }
            };
        }
        let configured = settings
            .config
            .clone()
            .or_else(|| std::env::var_os("OPENMIS_FIXTURE_CONFIG").map(PathBuf::from));
        return match recovery_fixture::run(
            configured.as_deref(),
            &settings.python,
            case,
            report.as_deref(),
        ) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("Recovery acceptance: {error}");
                ExitCode::from(1)
            }
        };
    }
    if let Task::Fence { config } = &cli.command {
        return match fencing::run(config) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("Installation fencing: {error}");
                ExitCode::from(1)
            }
        };
    }
    let check = match &cli.command {
        Task::Desktop {
            command:
                DesktopCommand::Build {
                    format,
                    root,
                    output,
                    ui_bundle,
                    build_directory,
                    tauri,
                    appimage_runtime,
                    python,
                },
        } => Some(desktop::build(
            root,
            match format {
                PackageFormat::Deb => "deb",
                PackageFormat::Appimage => "appimage",
            },
            output,
            ui_bundle,
            build_directory,
            desktop::BuildTools {
                tauri,
                python,
                appimage_runtime: appimage_runtime.as_deref(),
            },
        )),
        Task::Scenario {
            scenario: Scenario::SdkParity { clients },
        } => Some(scenarios::sdk_parity::run(clients)),
        Task::Scenario {
            scenario: Scenario::Collaboration { .. },
        } => Some(scenarios::recovery::collaboration(false)),
        Task::TestUi {
            client: GraphicalClient::Browser,
            suite,
            ..
        } if suite == "collaboration" => Some(scenarios::recovery::collaboration(true)),
        Task::Scenario {
            scenario: Scenario::SuppliedSchemaCatalog { bundle },
        } => Some(scenarios::governance::run(
            "supplied-schema-catalog",
            Some(bundle),
        )),
        Task::Scenario {
            scenario: Scenario::ProcessComposition,
        } => Some(scenarios::governance::run("process-composition", None)),
        Task::Scenario {
            scenario: Scenario::SchemaProposalReview,
        } => Some(scenarios::governance::run("schema-proposal-review", None)),
        Task::Scenario {
            scenario: Scenario::SchemaReviewBypassAndRevisionChange,
        } => Some(scenarios::governance::run(
            "schema-review-bypass-and-revision-change",
            None,
        )),
        Task::Scenario {
            scenario: Scenario::ApprovedSchemaUpdateAndConflicts,
        } => Some(scenarios::governance::run(
            "approved-schema-update-and-conflicts",
            None,
        )),
        Task::Scenario {
            scenario: Scenario::SecondSchemaProvider,
        } => Some(scenarios::governance::run("second-schema-provider", None)),
        Task::TestUi {
            client: GraphicalClient::Browser,
            suite,
            ..
        } if suite == "processes" => Some(scenarios::governance::run("browser-processes", None)),
        Task::TestUi {
            client: GraphicalClient::Browser,
            suite,
            ..
        } if suite == "forms" => Some(scenarios::forms::run()),
        Task::Scenario {
            scenario:
                Scenario::Files {
                    size,
                    include_afs_lifecycle,
                },
        } => Some(scenarios::files::run(size, *include_afs_lifecycle, false)),
        Task::TestUi {
            client: GraphicalClient::Browser,
            suite,
            ..
        } if suite == "search-files" => Some(scenarios::files::run("1MiB", true, true)),
        Task::TestUi {
            client,
            suite,
            settings,
            environment,
            case,
            report,
        } if matches!(suite.as_str(), "core" | "desktop") => Some(ui::run(
            match client {
                GraphicalClient::Browser => "browser",
                GraphicalClient::Desktop => "desktop",
            },
            suite,
            settings.as_deref(),
            environment.as_deref(),
            case.as_deref(),
            report.as_deref(),
        )),
        Task::GovernanceWorker { settings } => Some(scenarios::governance::worker(settings)),
        Task::Catalog { command } => Some(catalog::run(command)),
        Task::Load(options) => Some(load::run(options)),
        Task::AcceptanceReport(options) => Some(acceptance::run(options)),
        Task::Architecture {
            command: ArchitectureCommand::Check { root },
        } => Some(workspace_root(root.as_deref()).and_then(|root| architecture::check(&root))),
        Task::Contract {
            command: ContractCommand::Validate { root, scope },
        } => Some(workspace_root(root.as_deref()).and_then(|root| contracts::check(&root, scope))),
        _ => None,
    };
    if let Some(result) = check {
        return match result {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("{error}");
                ExitCode::from(1)
            }
        };
    }
    if let Task::Fixture {
        command: FixtureCommand::Seed {
            profile, settings, ..
        },
    } = &cli.command
    {
        let configured = settings
            .config
            .clone()
            .or_else(|| std::env::var_os("OPENMIS_FIXTURE_CONFIG").map(PathBuf::from));
        return match native_oracle::run(configured.as_deref(), &settings.python, profile) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("Native seed failed: {error}");
                ExitCode::from(1)
            }
        };
    }
    let fixture_request = match &cli.command {
        Task::Fixture {
            command: FixtureCommand::Prepare { settings, .. },
        } => Some(("prepare", settings)),
        Task::Fixture {
            command: FixtureCommand::Inspect { settings, .. },
        } => Some(("inspect", settings)),
        _ => None,
    };
    if let Some((action, settings)) = fixture_request {
        let configured = settings
            .config
            .clone()
            .or_else(|| std::env::var_os("OPENMIS_FIXTURE_CONFIG").map(PathBuf::from));
        return match fixture::run(action, configured.as_deref(), &settings.python) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("Fixture command failed: {error}");
                ExitCode::from(1)
            }
        };
    }
    eprintln!(
        "Requested command is not implemented yet: {:?}. No acceptance result was produced; see specs/001-openmis-foundation/tasks.md.",
        cli.command
    );
    ExitCode::from(2)
}
