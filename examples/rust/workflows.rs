//! Executable public API workflows; see examples/README.md.
use clap::{Parser, Subcommand, ValueEnum};
use openmis_client::{ClientOptions, Wire, dto, helpers::WaitOptions};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

mod asynchronous;
mod synchronous;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Clone, Copy, ValueEnum)]
enum Mode {
    Blocking,
    Async,
}

#[derive(Parser)]
struct Arguments {
    /// Explicit URL ending in /api/v1/.
    #[arg(long)]
    endpoint: String,
    #[arg(long)]
    token_file: PathBuf,
    #[arg(long, value_enum, default_value = "blocking")]
    mode: Mode,
    #[arg(long, default_value_t = 30)]
    timeout_seconds: u64,
    #[arg(long, default_value_t = 60)]
    retry_budget_seconds: u64,
    #[arg(long, default_value_t = 600)]
    wait_seconds: u64,
    #[arg(long)]
    allow_loopback_http: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// List available schema releases, following bounded pages.
    Catalog,
    PreviewModel {
        request: PathBuf,
        #[arg(long)]
        key: String,
    },
    ApplyModel {
        id: String,
        request: PathBuf,
        #[arg(long)]
        revision: String,
        #[arg(long)]
        key: String,
    },
    ProcessCreate {
        request: PathBuf,
        #[arg(long)]
        key: String,
    },
    ProcessPublish {
        id: String,
        request: PathBuf,
        #[arg(long)]
        revision: String,
        #[arg(long)]
        key: String,
    },
    ReviewCreate {
        request: PathBuf,
        #[arg(long)]
        key: String,
    },
    ReviewExport {
        id: String,
    },
    ReviewCheck {
        id: String,
        request: PathBuf,
        #[arg(long)]
        revision: String,
        #[arg(long)]
        key: String,
    },
    Files {
        kind: String,
        id: String,
    },
    /// Stream to a new file, refusing to overwrite an existing destination.
    Download {
        id: String,
        output: PathBuf,
    },
    /// A CreateTransferRequest containing exactly one file matching source size.
    Upload {
        request: PathBuf,
        source: PathBuf,
        #[arg(long)]
        key: String,
        #[arg(long)]
        finalize_key: String,
    },
    HandoverStatus {
        id: String,
    },
    HandoverRequest {
        request: PathBuf,
        #[arg(long)]
        key: String,
    },
    GroupCreate {
        request: PathBuf,
        #[arg(long)]
        key: String,
    },
    GrantCreate {
        request: PathBuf,
        #[arg(long)]
        key: String,
    },
    Wait {
        id: String,
    },
}

fn read<T: Wire>(path: &Path) -> Result<T> {
    Ok(T::from_json(&std::fs::read_to_string(path)?)?)
}
fn emit<T: Wire>(value: T) -> Result<()> {
    println!("{}", value.to_json()?);
    Ok(())
}
fn upload_manifest(
    path: &Path,
    source: &Path,
) -> Result<(dto::TransferTarget, dto::TransferFileInput)> {
    let mut request: dto::CreateTransferRequest = read(path)?;
    if request.files.len() != 1
        || request.files[0].size_bytes.0.parse::<u64>()? != source.metadata()?.len()
    {
        return Err("Supply exactly one manifest file matching the local source size".into());
    }
    Ok((request.target, request.files.remove(0)))
}
fn key(value: &str) -> openmis_client::MutationOptions {
    openmis_client::MutationOptions {
        idempotency_key: value.into(),
    }
}
fn conditional(value: &str, revision: &str) -> openmis_client::ConditionalMutationOptions {
    openmis_client::ConditionalMutationOptions {
        idempotency_key: value.into(),
        if_match: format!("\"{revision}\""),
    }
}
fn main() {
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}
fn run() -> Result<()> {
    let args = Arguments::parse();
    if !(1..=86400).contains(&args.wait_seconds) {
        return Err("wait-seconds must be within 1..86400".into());
    }
    let options = ClientOptions {
        bearer_token: Some(std::fs::read_to_string(&args.token_file)?.trim().to_owned()),
        allow_loopback_http: args.allow_loopback_http,
        timeout: Duration::from_secs(args.timeout_seconds),
        retry_budget: Duration::from_secs(args.retry_budget_seconds),
        ..ClientOptions::default()
    };
    let wait = WaitOptions {
        timeout: Duration::from_secs(args.wait_seconds),
        ..WaitOptions::default()
    };
    match args.mode {
        Mode::Blocking => synchronous::run(
            &openmis_client::blocking::Client::new(&args.endpoint, options)?,
            &args.command,
            &wait,
        ),
        Mode::Async => tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()?
            .block_on(async {
                asynchronous::run(
                    &openmis_client::Client::new(&args.endpoint, options)?,
                    &args.command,
                    &wait,
                )
                .await
            }),
    }
}
