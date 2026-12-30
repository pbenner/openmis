# Local SDK packages

The Python `openmis` and Rust `openmis-client` / `openmis-contracts` packages are
version 0.1.0. Their API contract is currently `0.1.0-design`, using `/api/v1/` on the
wire. Package versions and exact contract digests are recorded in the build manifest.
Local builds do not publish anything to a registry. Rust manifests retain `publish = false`.

Python declares `>=3.11`; the package qualification cohort is CPython 3.11, 3.12,
3.13, 3.14 and 3.15 on Linux x86-64 glibc. A `py3-none-any` wheel contains pure Python
SDK code, but that wheel tag alone does not qualify every platform or interpreter.
Other systems, architectures, future releases and free-threaded builds require their
own execution evidence. Rust declares toolchain 1.101 / edition 2024; the local
qualification uses Linux x86-64 and checks default async and optional blocking builds.

## Build

Use the locked development setup and source `dev/environment.sh` for the workspace
Rust toolchain. Build into a fresh output directory:

```sh
uv run --frozen python tools/build_sdk_packages.py --output 'artifacts/sdk packages'
```

The builder invokes the actual Python and Cargo package manifests. It builds a Python
source distribution, then builds the wheel from that distribution. The wheel contains
`py.typed` and both offline JSON schemas. Cargo creates separate `.crate` archives;
the contract crate embeds byte-identical schema resources within its own package.
`generate_wire_types.py --check` rejects stale Rust schema copies, and the package
builder also compares Python/Rust resources against the authoritative contracts.

The Rust client depends on the accompanying unpublished contract crate. Its archive
is assembled with Cargo's `--exclude-lockfile --no-verify` options so Cargo does not
try to resolve that unpublished package from crates.io. Qualification is mandatory:
it extracts both archives, installs them as local path dependencies in an independent
consumer, creates and retains the consumer lockfile, then compiles and executes the
SDK contract tests with `--locked --offline`. The contract archive itself also passes
Cargo's normal package verification. Workspace-only test/example paths are deliberately
excluded by Cargo; the independent consumer receives its own test sources and data.

Output `manifest.json` records archive checksums, versions, schema digests and source
manifest/lockfile digests. A build alone reports `pending-installed-tests`. Existing
output directories are refused so previous attempts and failures remain inspectable.

## Install in another project

Install the wheel into a separate virtual environment:

```sh
uv venv --python 3.11 client-environment
uv pip install --python client-environment/bin/python \
  'artifacts/sdk packages/python/openmis-0.1.0-py3-none-any.whl'
```

For Rust, extract both archives beside your consumer and configure explicit local
paths. For the builder's already extracted layout, a consumer adjacent to `packages/`
can use:

```toml
[dependencies]
openmis-client = { path = "../packages/openmis-client-0.1.0", features = ["blocking"] }

[patch.crates-io]
openmis-contracts = { path = "../packages/openmis-contracts-0.1.0" }
```

Omit the `blocking` feature for an async-only consumer. Use the consumer's own lockfile;
there is no globally installed Rust runtime library or `cargo install` binary. The
[workflow examples](../examples/README.md) show explicit endpoints, credentials,
timeouts, streaming and independent client instances.

## Qualify the installed artifacts

`tools/qualify_sdk_packages.py` requires Linux Bubblewrap, the explicit Cargo and
rustup directories, and explicit interpreter paths. Supply one interpreter for each
minor version in the qualification cohort. Paths below are placeholders for your
installed runtimes and toolchain cache, resolved from the invocation directory:

```sh
uv run --frozen python tools/qualify_sdk_packages.py \
  --packages 'artifacts/sdk packages' \
  --python runtimes/python3.11/bin/python3.11 \
  --python runtimes/python3.12/bin/python3.12 \
  --python runtimes/python3.13/bin/python3.13 \
  --python runtimes/python3.14/bin/python3.14 \
  --python runtimes/python3.15/bin/python3.15 \
  --bwrap tools/bin/bwrap --cargo-home .cache/cargo --rustup-home .cache/rustup \
  --report artifacts/acceptance/sdk-packages.json
```

The harness installs the wheel and hash-locked runtime dependencies into independent
virtual environments. Test dependency versions are constrained by the workspace lock.
It resolves interpreter symlinks before constructing environments. For every run, it
mounts the installed packages read-only, hides the checkout, disables external networking
and launches from an unrelated directory containing spaces and Unicode. Python probes
check the actual imported distribution/version, typing marker, all 96 sync/async methods
and embedded schema hashes before running the SDK contract/helper/stream suites. Rust
uses the extracted archives and an explicit local dependency patch, with a separate
writable build directory and dependency cache. It executes its HTTP-peer suite with
both feature selections. HTTP peers run locally inside the isolated environment.

Failures stop qualification with a nonzero exit; no passing report is written. Logs
and intermediate packages remain in the selected directory. A failed attempt can be
preserved and rerun into a new build directory. The report lists each interpreter,
actual test counts, platform, package digests and limitations. These checks establish
local package functionality and relocation; native four-client parity and production
support remain later acceptance gates.
