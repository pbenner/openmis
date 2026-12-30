//! Persistent conformance driver. Only typed public SDK methods perform HTTP IO.
use openmis_client::{
    ByteRange, ClientOptions, ConditionalMutationOptions, Error, MutationOptions, Result, Wire,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    io::{BufRead, Write},
    path::PathBuf,
    time::Duration,
};
use tokio::io::AsyncWriteExt;
mod asynchronous;
mod synchronous;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Initialization {
    endpoint: String,
    token: Option<String>,
    #[serde(default = "timeout")]
    timeout_seconds: u64,
    #[serde(default = "timeout")]
    retry_budget_seconds: u64,
    #[serde(default)]
    max_retries: u8,
    #[serde(default)]
    allow_loopback_http: bool,
}
fn timeout() -> u64 {
    30
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    operation: String,
    #[serde(default)]
    path: BTreeMap<String, String>,
    #[serde(default)]
    query: BTreeMap<String, serde_json::Value>,
    body_json: Option<String>,
    idempotency_key: Option<String>,
    if_match: Option<String>,
    input_file: Option<PathBuf>,
    output_file: Option<PathBuf>,
    length: Option<u64>,
    sha256: Option<String>,
    range: Option<(u64, Option<u64>)>,
    poll_timeout_ms: Option<u64>,
}
impl Input {
    fn path(&self, name: &str) -> Result<&str> {
        self.path
            .get(name)
            .map(String::as_str)
            .ok_or(Error::Configuration("path parameter"))
    }
    fn body(&self) -> Result<&str> {
        self.body_json
            .as_deref()
            .ok_or(Error::Configuration("body_json"))
    }
    fn input_file(&self) -> Result<&PathBuf> {
        self.input_file
            .as_ref()
            .ok_or(Error::Configuration("input_file"))
    }
    fn mutation(&self) -> Result<MutationOptions> {
        Ok(MutationOptions {
            idempotency_key: self
                .idempotency_key
                .clone()
                .ok_or(Error::Configuration("idempotency_key"))?,
        })
    }
    fn conditional(&self) -> Result<ConditionalMutationOptions> {
        Ok(ConditionalMutationOptions {
            idempotency_key: self.mutation()?.idempotency_key,
            if_match: self
                .if_match
                .clone()
                .ok_or(Error::Configuration("if_match"))?,
        })
    }
    fn range(&self) -> Result<Option<ByteRange>> {
        Ok(self.range.map(|(start, end_inclusive)| ByteRange {
            start,
            end_inclusive,
        }))
    }
}
#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Reply {
    Json {
        json: String,
    },
    Empty,
    Download {
        length: u64,
        sha256: String,
    },
    Problem {
        json: String,
    },
    Error {
        category: &'static str,
        message: String,
    },
}
fn wire<E: std::fmt::Display>(_: E) -> Error {
    Error::Protocol {
        schema: "typed driver input",
        path: String::new(),
    }
}
fn failure(error: Error) -> Reply {
    if let Error::Problem(problem) = &error {
        return match problem.to_json() {
            Ok(json) => Reply::Problem { json },
            Err(_) => Reply::Error {
                category: "protocol",
                message: "Invalid structured problem".into(),
            },
        };
    }
    let category = match &error {
        Error::Configuration(_) => "configuration",
        Error::Transport { .. } => "transport",
        Error::Timeout { .. } => "timeout",
        Error::Protocol { .. } => "protocol",
        Error::UnsupportedVariant { .. } => "unsupported_variant",
        Error::UnsupportedVersion => "unsupported_version",
        Error::UnsupportedOperation(_) => "unsupported_operation",
        Error::ResponseTooLarge => "response_too_large",
        Error::ResultPruned(_) => "result_pruned",
        Error::OperationCancelled(_) => "cancelled",
        Error::ChecksumMismatch { .. } => "checksum_mismatch",
        Error::TransferUnavailable(_) => "transfer_unavailable",
        Error::InvalidRange => "invalid_range",
        Error::InvalidChunk => "invalid_chunk",
        Error::Problem(_) => unreachable!(),
    };
    Reply::Error {
        category,
        message: error.to_string(),
    }
}
fn destination(input: &Input) -> Result<std::fs::File> {
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(
            input
                .output_file
                .as_ref()
                .ok_or(Error::Configuration("output_file"))?,
        )
        .map_err(|_| Error::Configuration("fresh output_file"))
}
fn download(mut stream: openmis_client::blocking::DownloadStream, input: &Input) -> Result<Reply> {
    use std::io::Read;
    let mut output = destination(input)?;
    let mut hash = Sha256::new();
    let mut length = 0;
    let mut buffer = vec![0; 65536];
    loop {
        let count = stream.read(&mut buffer).map_err(|_| Error::Transport {
            operation: "download",
        })?;
        if count == 0 {
            break;
        }
        output
            .write_all(&buffer[..count])
            .map_err(|_| Error::Configuration("output_file"))?;
        hash.update(&buffer[..count]);
        length += count as u64;
    }
    Ok(Reply::Download {
        length,
        sha256: format!("{:x}", hash.finalize()),
    })
}
async fn download_async(
    mut stream: openmis_client::DownloadStream,
    input: &Input,
) -> Result<Reply> {
    let mut output = tokio::fs::File::from_std(destination(input)?);
    let mut hash = Sha256::new();
    let mut length = 0;
    while let Some(bytes) = stream.next_chunk().await? {
        output
            .write_all(&bytes)
            .await
            .map_err(|_| Error::Configuration("output_file"))?;
        length += bytes.len() as u64;
        hash.update(&bytes);
    }
    output
        .flush()
        .await
        .map_err(|_| Error::Configuration("output_file"))?;
    Ok(Reply::Download {
        length,
        sha256: format!("{:x}", hash.finalize()),
    })
}
enum Driver {
    Async {
        runtime: tokio::runtime::Runtime,
        client: openmis_client::Client,
    },
    Blocking(openmis_client::blocking::Client),
}
impl Driver {
    fn new(mode: &str, init: Initialization) -> Result<Self> {
        let options = ClientOptions {
            bearer_token: init.token,
            allow_loopback_http: init.allow_loopback_http,
            timeout: Duration::from_secs(init.timeout_seconds),
            retry_budget: Duration::from_secs(init.retry_budget_seconds),
            max_retries: init.max_retries,
            ..Default::default()
        };
        match mode {
            "rust-async" => {
                let runtime = tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(2)
                    .enable_all()
                    .build()
                    .map_err(|_| Error::Configuration("runtime"))?;
                let client = runtime
                    .block_on(async { openmis_client::Client::new(&init.endpoint, options) })?;
                Ok(Self::Async { runtime, client })
            }
            "rust-blocking" => Ok(Self::Blocking(openmis_client::blocking::Client::new(
                &init.endpoint,
                options,
            )?)),
            _ => Err(Error::Configuration("surface")),
        }
    }
    fn invoke(&self, input: &Input) -> Result<Reply> {
        if input.operation == "wait_operation" {
            let options = openmis_client::helpers::WaitOptions {
                timeout: Duration::from_millis(input.poll_timeout_ms.unwrap_or(500)),
                poll_interval: Duration::from_millis(50),
            };
            let id = input.path("operation_id")?;
            let result = match self {
                Self::Async { runtime, client } => {
                    runtime.block_on(client.wait_operation(id, &options))
                }
                Self::Blocking(client) => client.wait_operation(id, &options),
            }?;
            return Ok(Reply::Json {
                json: result.to_json().map_err(wire)?,
            });
        }
        match self {
            Self::Async { runtime, client } => {
                runtime.block_on(asynchronous::invoke(client, input))
            }
            Self::Blocking(client) => synchronous::invoke(client, input),
        }
    }
}
fn read_frame(
    reader: &mut impl BufRead,
) -> std::result::Result<Option<String>, Box<dyn std::error::Error>> {
    let mut bytes = Vec::new();
    std::io::Read::take(reader, 76 * 1024 * 1024 + 1).read_until(b'\n', &mut bytes)?;
    if bytes.is_empty() {
        return Ok(None);
    }
    if bytes.len() > 76 * 1024 * 1024 || bytes.last() != Some(&b'\n') {
        return Err("Invalid driver frame".into());
    }
    Ok(Some(String::from_utf8(bytes)?))
}
fn run() -> std::result::Result<(), Box<dyn std::error::Error>> {
    let mode = std::env::args()
        .nth(1)
        .ok_or("Explicit driver surface required")?;
    let mut input = std::io::stdin().lock();
    let mut output = std::io::stdout().lock();
    let initialization: Initialization =
        serde_json::from_str(&read_frame(&mut input)?.ok_or("Missing initialization")?)
            .map_err(|_| "Invalid initialization")?;
    let driver = Driver::new(&mode, initialization)?;
    writeln!(output, "{{\"kind\":\"ready\"}}")?;
    output.flush()?;
    while let Some(frame) = read_frame(&mut input)? {
        let reply = match serde_json::from_str::<Input>(&frame) {
            Ok(request) => driver.invoke(&request).unwrap_or_else(failure),
            Err(_) => Reply::Error {
                category: "driver_input",
                message: "Invalid driver frame".into(),
            },
        };
        serde_json::to_writer(&mut output, &reply)?;
        writeln!(output)?;
        output.flush()?;
    }
    Ok(())
}
fn main() {
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}
