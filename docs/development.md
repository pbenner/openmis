# OpenMIS development

OpenMIS is being implemented from `specs/001-openmis-foundation/tasks.md`.
The initial files establish build and test infrastructure. They do not provide a
complete product, desktop application, SDK, or certified openBIS adapter yet.
The implemented service foundation and shared login/operation UI are described in
[ui.md](ui.md) and [implementation-status.md](../specs/001-openmis-foundation/implementation-status.md).

Use Rust 1.101.0 (edition 2024), uv 0.13.7, and the project-local `.venv`.
The development interpreter is Python 3.14; public Python packages target Python 3.11+.
Dependency declarations and lockfiles must change together.

```bash
source dev/environment.sh
make setup
make check-core
make build-ui
```

The environment script selects `.cache/rustup` and `.cache/cargo` when a local Rust
installation exists. Otherwise the ordinary rustup installation and
`rust-toolchain.toml` apply. Make selects that local installation automatically.
No change to the user's global shell profile is needed.
The environment script also removes empty `LIBRARY_PATH` entries for project builds:
otherwise GCC can interpret this workspace's `specs/` directory as its own specs file.
Nonempty user library directories are preserved; Make sources the same environment.

The complete `make check` also needs Linux desktop libraries. On Ubuntu 24.04 the
CI dependency installation is recorded in `.github/workflows/checks.yml`.
Missing native libraries are a failed build prerequisite; `check-core` is explicitly
a narrower development check and never substitutes for the desktop build gate.

`make lint` and `make check` run `make build-ui` before compiling the desktop crate.
This installs the pinned wasm-bindgen CLI under `.cache/wasm-tools` on first use,
builds the shared UI and stages its HTML, JavaScript, CSS and WASM in `dist/desktop`.
Run `make build-ui` first when invoking Cargo directly for the desktop crate on a
fresh checkout or after UI changes. Generated assets stay out of version control.

`make format` applies Rust/Python formatting. `make check` checks formatting, Clippy,
Ruff, Python typing, and unit tests. `make test-integration` separately requires a
verified, running native reference installation; absent fixtures fail explicitly.
Every added test suite must be registered with Cargo/pytest and the required commands.
The native adapter and UI/SDK/load acceptance commands are tracked in the task list.

## Structure and configuration requirements

[Constitution v1.1.0](../.specify/memory/constitution.md) and the
[configuration contract](../specs/001-openmis-foundation/contracts/configuration.md)
require explicit module ownership, dependency injection at entry points, and domain rules
independent of transport/storage implementations. Keep openBIS layout assumptions inside
versioned compatibility adapters. Do not scatter deployment paths, endpoint literals or
environment lookups throughout application modules.

Resolve typed server/worker settings once, using documented options/environment/file/default
precedence. Configured relative roots use the selected configuration file's directory,
or an explicit absolute base if there is no file. Pass validated settings to components.
Use path/platform/resource APIs and configurable owned directories; installed applications
must run without the checkout or a particular working directory. Documentation commands
may state a workspace-root base, but that is not an implicit runtime path contract.

T013/T015/T017 will register configuration/boundary tests and align current scaffold examples
with these rules. Q01–Q08 also require client isolation and relocation evidence, including
spaces/non-ASCII paths and read-only application files. The current `make check` setup
results predate these additions; they do not prove these new gates. Future required checks
must include them locally and in CI, with final results aggregated by T148/T149.

## Dependency purposes

| Dependency | Required responsibility |
| --- | --- |
| Tokio / Axum | Async runtime and one public HTTP API |
| SQLx with PostgreSQL and rustls | Explicit native SQL adapters and separate control store |
| Leptos / Tauri | Shared Rust UI and Linux desktop shell |
| reqwest / HTTPX | Rust and pure-Python public client transports |
| Serde / serde_json | Contract wire values, including lossless numeric JSON handling |
| jsonschema (Rust, exact numbers, no network/file resolver) | Shared offline wire validation against embedded schemas |
| Clap / toml | Typed development CLI and configuration parsing |
| syn / quote (xtask only) | Rust syntax inspection for dependency and side-effect boundaries |
| Hatchling | Reproducible pure-Python package builds |
| pytest / jsonschema | Behavioral and JSON contract checks |
| Playwright / pinned Chromium | Actual shared WASM UI behavior, keyboard/zoom and session boundaries |
| Ruff / mypy | Python formatting, linting and static typing |
| Spec Kit | Existing specification workflow, pinned to its installed Git revision |

Selected published versions were checked against the primary package registries.
The Rust APIs are documented by [Axum](https://docs.rs/axum/0.8.9/axum/),
[SQLx](https://docs.rs/sqlx/0.9.1/sqlx/), and
[Leptos](https://docs.rs/leptos/0.8.23/leptos/).
The locked native/WASM/desktop dependency smoke builds and setup checks passed T008.
See `fixtures/manifests/build-environment.json` for measured scope, versions and logs.
Cargo reports unused dependencies in intentionally incomplete boundary crates; later
implementation tasks add their actual public behavior.

## Desktop libraries without system installation

This workspace's restricted environment cannot run sudo. For the setup smoke build,
Ubuntu desktop dependencies were downloaded with APT verification and extracted into
`.cache/desktop-sysroot`; package maintainer scripts were not executed. This is a local
build dependency tree, not an installed or tested desktop runtime. System installations
can use the normal CI package list instead.

The following preparation uses the host's Ubuntu 24.04 source/keyring configuration
and writes only local package state and extracted files:

```bash
mkdir -p .cache/apt/lists/partial .cache/apt/archives/partial .cache/desktop-sysroot
apt_options=(
  -o "Dir::State::lists=$PWD/.cache/apt/lists"
  -o "Dir::Cache::archives=$PWD/.cache/apt/archives"
  -o "Dir::State::extended_states=$PWD/.cache/apt/extended_states"
  -o Dir::Etc::sourceparts=-
  -o Dir::Etc::sourcelist=/etc/apt/sources.list.d/ubuntu.sources
  -o Debug::NoLocking=true
)
apt-get "${apt_options[@]}" update
apt-get "${apt_options[@]}" --download-only --no-install-recommends -y install \
  libwebkit2gtk-4.1-dev libgtk-3-dev libxdo-dev librsvg2-dev patchelf
for package in .cache/apt/archives/*.deb; do
  dpkg-deb --extract "$package" .cache/desktop-sysroot
done
```

Use a fresh extraction directory/cache when changing package versions. Relocate the
extracted pkg-config files once (system pkg-config files stay unchanged):

```bash
.venv/bin/python - <<'PY'
from pathlib import Path
root = Path('.cache/desktop-sysroot').resolve()
for path in root.rglob('*.pc'):
    original = path.read_text()
    if str(root) not in original:
        path.write_text(original.replace('/usr', str(root / 'usr')))
PY
source dev/environment.sh
source dev/desktop-environment.sh
make check
```

The package/version/digest inventory and actual build results are recorded under
`fixtures/manifests/`. Full GUI testing, desktop packaging, and X11/Wayland behavior
remain later acceptance tasks.

## Isolation and evidence

Reference source and binary downloads stay under `references/openbis/`; generated
test data, runtime files, and reports stay under ignored `artifacts/` and `dev/local/`.
Commit the fixture manifests and source identities, never real user data or credentials.
Never migrate the native database to initialize OpenMIS. Control-store migrations
must use their own connection and explicit database identity.

The checksum-verified 7.0.0 release tarball and its bundled sources are the implementation
baseline; a complete Git/Software Heritage source tree is optional. Installer inspection
and runtime probes established Java 21 and PostgreSQL 18.7; the running AS/DSS/AFS fixture
and its database/storage inventory remain prerequisites. A source download, clean build,
runtime probe or JSON-schema pass does not certify
native reads/writes. Only measured round trips and recovery evidence can do that.

## Shared wire boundary

`openmis-contracts` exposes typed API DTOs in `dto`, metadata bundle DTOs in `bundle`,
and lossless value helpers in `values`. Use `Wire::from_json`/`to_json` at public
boundaries; direct Serde derives describe structure and do not replace validation.
`decode`/`validate` also support named schemas. Errors identify a code and JSON pointer
without echoing submitted values. Required nullable fields and optional fields remain
distinct; update fields use `Presence<Nullable<T>>` where all three states are meaningful.
Integer/decimal property values remain decimal strings; raw JSON uses arbitrary precision.

The validator embeds both contracts and resolves references offline. Format checks are
enabled. Shared wire checks additionally enforce JSON text syntax, homogeneous arrays,
placement shape, nonempty entity updates and filter size limits. Domain authorization,
native compatibility, source approval and model semantics remain their owning layers'
responsibilities. Structural validity never establishes approval or compatibility.

Regenerate structural DTOs after editing the contracts:

```bash
python3 tools/generate_wire_types.py
cargo fmt --all
cargo test --locked -p openmis-contracts --test wire_values
```

The generator derives its default checkout from its own location and accepts explicit
`--contracts` and `--output` directories. The independent corpus in
`tests/contracts/wire-cases.json` is checked by Python JSON Schema and by Rust boundary
validation and typed serialization. Adding a schema requires adding its corpus and typed
dispatch coverage. Rust jsonschema 0.68.0 is pinned with default features disabled and
`arbitrary-precision` enabled; native and WASM builds are checked.

## PostgreSQL participant protocol fixtures

`tools/participant_fixture.py` takes explicit absolute `--reference-config`,
`--control-manifest` and fresh `--output` paths. Use a separate control fixture for
operation/participant tests; these tests explicitly enable its control installation.
The helper creates two scratch databases and generation/recovery roles in that private
PostgreSQL cluster, never in the native openBIS cluster. Preserve its private environment
file (mode 0600) and public manifest. Reprovisioning existing roles/databases fails.

Run the registered Rust participant suite through `tools/control_fixture.py` with
`--reference-config <absolute-config> test --manifest <absolute-control-manifest>
--suite participants --participant-env-file <absolute-private-environment>`.
The helper builds the test binary and runs it in the private fixture network without
host ports. `--suite operations` runs the related store regressions. The incident test
creates and retains a separate control database named `incident_fixture_<unique-id>`;
its unresolved evidence is intentional and must not be deleted to claim recovery success.

Direct `cargo test -p openmis-coordination --test participants` requires the same explicit
fixture environment and network access. The suite does not use or mutate native research
tables. Writer fencing, native business-result verification and storage publication have
separate later acceptance gates.

The actual coordinator-process recovery matrix and its isolated fixture inputs are described
in [recovery-fixtures.md](recovery-fixtures.md). It requires both native-reference and separate
control-cluster manifests; missing fixtures fail explicitly.

Native metadata normalization and reference/uniqueness checks are described in
[native-validation.md](native-validation.md). The adapter suites take distinct,
explicit native evidence inputs: `--oracle-evidence` for seeded record observations,
`--catalog-evidence` for definition inventories, and `--validation-evidence` for
native API value probes. These map to `OPENMIS_NATIVE_OBSERVATIONS`,
`OPENMIS_NATIVE_CATALOG` and `OPENMIS_NATIVE_VALIDATION_OBSERVATIONS` when running
Cargo tests directly. Missing evidence is a test failure.

The compatibility crate pins `chrono` for calendar/offset validation, `roxmltree`
for bounded XML parsing without external resolution, and `url` for hyperlink
syntax validation. JSON validation retains the original native text. These
dependencies stay in the versioned adapter; the domain remains independent.

[Canonical reads](canonical-reads.md) documents the authorized reader and its
control-store publication implementation. Its `records` and `canonical-reads`
fixture suites are separate from the broader, still-unfinished US1 roundtrip gate.

## Standalone startup checks

Use a non-root Linux account with a writable private temporary directory,
an executable temporary filesystem, procfs and loopback networking. Install
the pinned Rust toolchain, build dependencies and PostgreSQL 18 server and
client binaries. No running PostgreSQL service or native fixture is needed.

```sh
export PG18_TEST_BIN=/usr/lib/postgresql/18/bin
export TMPDIR=/tmp
make test-standalone
OPENMIS_TEST_ABSOLUTE_ROOTS=1 make test-standalone
cargo test --locked -p openmis-server --test configuration
```

Each case starts a private cluster with `initdb` and `pg_ctl`, Unix sockets
inside a mode-0700 directory and no TCP database listener. Keep temporary
directory names short enough for Unix sockets. The harness uses `psql` for
a competing creator and lock loss. A disposable cluster administrator creates
separate setup, owner, reader, control, writer and recovery principals.
Trust authentication and disabled fsync are confined to disposable clusters.
The API and worker receive only their respective secrets. A loopback OIDC
fixture provides signed challenges. SQL barriers and process termination
exercise lease loss, preparation, durable decisions and publication.

Missing binaries, wrong PostgreSQL version or unavailable isolation fail the
job. To reproduce a case run, for example,
`cargo test --locked -p openmis-server --test standalone -- writer_failures::interrupted_saves --nocapture`.
Read the failing boundary and operation outcome before retrying. Keep database
credentials out of reports. The separate `make check` and native startup
checks retain their own prerequisites and acceptance evidence.
