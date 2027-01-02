# Quickstart and End-to-End Validation Guide

This is the **implementation acceptance guide**. The Rust/uv workspace, setup checks,
typed development CLI and deployment template now exist. Native, WASM and desktop
dependency smoke builds pass. Native fixture preparation, inspection and seeding are implemented.
Product workflows remain unimplemented; most commands below define interfaces to complete and have
not passed as product tests. See [implementation status](implementation-status.md).

Run commands from the repository root. Use isolated synthetic/reference fixtures, never
a production installation, for automated handover and failure tests.

## 0. Verify the upstream input for the required patched reference

OpenMIS development and native acceptance use
`openbis-7.0.0-openmis-null-array-history-1`. The downloaded tarball is the upstream
input; it must be combined with the exact local patch before an installation becomes
the current behavioral reference. The
[patch manifest](../../fixtures/manifests/openbis-7.0.0-null-array-history.json) records
the patched JAR digest, installed fixture and
[candidate profile](../../fixtures/openbis-7.0.0/compatibility-profile.patched.json).

This preparation helper is available now:

```bash
.venv/bin/python tools/fetch_openbis_releases.py
```

It uses [the reference lock file](../../references/openbis/sources.lock.json), verifies
the cached `references/openbis/.downloads/openbis-release-7.0.0+1782999440.tar.gz`
against its pinned checksums, and downloads it only when needed. Use its bundled API/shared
Java sources, Python/JavaScript client sources, and installer together with the
[patch source](../../references/openbis/patches/null-array-history/README.md) as implementation
inputs. The extracted Java source ZIP and its provenance are recorded in
[api-sources.json](../../references/openbis/api-sources.json). The installer payload is
inventoried and extracted with retained licenses, member digests and explicit source gaps.

The [reference setup notes](../../references/openbis/README.md) describe optional Git and
Software Heritage helpers for specific missing source. Waiting for either is not an
implementation prerequisite. Complete server source coverage remains unverified; the
native reference now runs from the pinned bundle. The downloaded 7.1.0 bundle is optional and deferred.
A verified release tarball does not itself establish runtime or database compatibility.

## 1. Prerequisites and reproducible setup

Required: Git, uv, Rust tooling, container engine with Compose, and the Linux build/runtime
dependencies in the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/).
The fixture host needs enough resources for the selected test profile; the full scale
profile is described in plan.md.

Cargo.lock, rust-toolchain.toml, pyproject.toml and uv.lock now pin the build baselines.
Spec Kit remains in the declared development dependencies at its original pinned revision.
For the workspace-local Rust installation, first run `source dev/environment.sh`.
The optional local desktop-library setup is documented in
[development.md](../../docs/development.md). All cargo package names below are part of
the workspace interface.

```bash
rustup toolchain install 1.101.0 --profile minimal --component rustfmt --component clippy
rustup target add wasm32-unknown-unknown --toolchain 1.101.0
uv sync --frozen --all-packages --group dev
cargo build --locked --workspace --exclude openmis-desktop
cargo run --locked -p xtask -- ui build
```

The setup checks that currently run are `make check` and `make build-ui` (the latter
compiles the WASM crate; it does not produce a working browser application). The typed
`xtask ui build` interface still exits with an explicit unimplemented error until the
asset pipeline exists. Rust 1.101.0 is installed locally; the Python packages currently
contain scaffolding rather than public SDK methods.

## 2. Prepare and inspect the upstream input fixture

```bash
export OPENMIS_UPSTREAM_FIXTURE_CONFIG="$PWD/dev/local/fixture.json"
export OPENMIS_FIXTURE_CONFIG="$OPENMIS_UPSTREAM_FIXTURE_CONFIG"
# Preparation requires a new output directory and container-name prefix.
cargo run --locked -p xtask -- fixture prepare --target openbis-7.0.0 --config "$OPENMIS_FIXTURE_CONFIG"
cargo run --locked -p xtask -- fixture inspect --all
```

These commands prepare the preserved upstream input; they do not apply the local patch.
The existing upstream fixture is already prepared; run `inspect` directly for it. For a new
installation, adapt [the example configuration](../../dev/reference.fixture.example.json)
and follow [the native fixture notes](../../dev/README.md). Input/output paths resolve
from the selected configuration file, independently of the working directory. Preparation
starts the native services itself, without publishing ports. Its Podman profile does not
start the separate control-store/identity services in the Compose template.

The runner uses the exact 7.0.0 release bundle SHA-256 in sources.lock.json, verifies the
installer-supported PostgreSQL major, pins image digests/patch versions, and produces
manifests under the configured output root and manifest path. It reports release bundle and installer digests,
observed build identity, known source provenance (a verified commit may be unknown),
database schema-version records and migration inventory, fingerprints of database structure,
sequences/triggers/functions, authorization settings, file layouts, configured auxiliary
databases and configured validation behavior. The fixture harness requires the release
bundle digest and accepts an unknown verified source commit. Native seeded observations
are available; T054 now also records passing OpenMIS core-record differential acceptance.

Expected: no invented database schema number and no unrecorded moving image tag. Failure to obtain
or inspect the 7.0.0 reference installation is a test failure, not a skipped passing
compatibility run. An unavailable full source checkout alone does not fail this gate.
All synthetic fixture credentials stay in local test configuration.

## 3. Seed the upstream input, select the patched reference and complete deployment

```bash
cargo run --locked -p xtask -- fixture seed --target openbis-7.0.0 --profile acceptance
```

`fixture seed` is implemented and has passed on the native reference. Run it once on a
fresh prepared fixture; the existing local fixture is already seeded. Repeated attempts
fail without replacing its evidence. The seed covers all 16 inventoried value types,
custom/shared placements, relationships, native ACLs, history, deletion/restoration,
protected types, DSS/AFS bytes, snapshots/trash and missing files. Each inspection keeps
a separate evidence snapshot. Optional archive and plugin profiles remain unverified.
All nine US1 scenario groups have executors: native reads, nullable arrays, mutations,
repeated roundtrips, authorization, unsupported installations and physical handover
with interruption and unresolved-work cases. All nine groups and 30 cases passed
on a fresh patched fixture. The measured `native.records` profile and ordinary
controller activation in both directions are linked from `artifacts/acceptance/us1.json`.
The broader Compose profile still requires control and identity configuration.

Before running OpenMIS scenarios, use the patched cycle fixture identified by the patch
manifest. For an existing patched instance, verify its two installed AS/DSS server JAR
copies against `patched_server_sha256`; do not rerun fresh preparation or reapply the
patch. For a new instance, first prepare a separate physical copy with
`tools/compatibility_fixture.py`, using the seeded upstream configuration and explicit
output root, container prefix and native mount. Then build and apply the patch with
the following existing helpers. All `OPENBIS_*` path variables below must be explicitly
set to absolute paths; output/evidence directories must be fresh. Full variable meanings
and rollback details are in the [patch instructions](../../references/openbis/patches/null-array-history/README.md).

```bash
uv run --frozen python tools/patch_openbis_history.py \
  --original "$OPENBIS_UPSTREAM_JAR" --libraries "$OPENBIS_LIBRARY_DIR" \
  --jdk "$OPENBIS_JDK_DIR" --patch-directory "$OPENBIS_PATCH_SOURCE_DIR" \
  --output "$OPENBIS_PATCH_OUTPUT_DIR"
uv run --frozen python tools/apply_openbis_history_patch.py \
  --fixture-config "$OPENBIS_CYCLE_CONFIG" --patch-manifest "$OPENBIS_PATCH_BUILD_MANIFEST" \
  --catalog-queries "$OPENBIS_CATALOG_QUERIES" --evidence "$OPENBIS_PATCH_INSTALL_EVIDENCE" \
  --fixture-only

# Select the verified patched instance for subsequent OpenMIS work.
export OPENMIS_FIXTURE_CONFIG="$OPENBIS_CYCLE_CONFIG"
```

Select `fixtures/openbis-7.0.0/compatibility-profile.patched.json` in assessment/operator
configuration and collect fresh observations. Keep the upstream seed and prior evidence
as historical inputs; a patch manifest is not a substitute for a seed manifest.
The implemented public scenarios embed this candidate and patch manifest and verify
the actual AS/DSS library copies and running workers before and after execution.
The release-family flag `--target openbis-7.0.0` alone neither applies the patch nor
proves its presence. Configure explicit private reader/control bindings as described
in [native scenario instructions](../../docs/native-compatibility-scenarios.md), then run:

```bash
cargo run --locked -p xtask -- fixture verify-read-only --target openbis-7.0.0 \
  --config "$OPENMIS_FIXTURE_CONFIG" --scenario-settings "$OPENMIS_COMPATIBILITY_SETTINGS" \
  --case read-only-inventory --case-report "$OPENMIS_CASE_REPORT"
```

The fixture-only handover runner must stop/fence outgoing writers, verify settled queues
and journals, terminate residual sessions, verify storage ownership, and activate OpenMIS
only when all checks pass. Operator production procedures are defined separately in
contracts/compatibility.md; no test flag can authorize production fencing.
Unresolved work is preserved and blocks activation. Test fixture setup may exercise
unqualified ownership transitions before acceptance receipts exist; those transitions
grant no compatibility certification. Once all 30 native cases pass, the qualification
helper archives seven scoped US1 receipts and produces a separate `core-records-profile.json`.
The ordinary activation path must pass using that real evidence. The embedded patched
candidate stays empty; full product certification remains T150.

The server foundation now supports configuration checking and read-only startup. Adapt
`dev/openmis.fixture.toml` to reachable, initialized databases, export its named secret
sources, and create its explicitly configured owned directories. Paths are relative to
the selected file, including overrides. The native reader must be a restricted SELECT
role; fixture administrator credentials are rejected. The local container runner exposes
no host database port, so use `tools/server_fixture.py` for its private-network checks.
See [server settings](../../docs/server-configuration.md) and [fixture commands](../../dev/README.md).

```bash
cargo run --locked -p openmis-server -- config check --config dev/openmis.fixture.toml
cargo run --locked -p openmis-server -- serve --config dev/openmis.fixture.toml
```

In a second terminal:

```bash
cargo run --locked -p openmis-server -- worker --config dev/openmis.fixture.toml
```

Write admission currently stays disabled and the worker has no mutation dispatch.
Health is available; authenticated capability negotiation, UI assets and the following
handover workflow depend on their later tasks. After those tasks pass, in a third terminal
perform the verified transition:

```bash
cargo run --locked -p xtask -- handover --target openbis-7.0.0 --to openmis --fixture-only
```

Expected: browser assets and /api/v1/capabilities are available on the configured fixture
origin; authorization maps to seeded identities; operations survive across API requests.
The source databases retain their original database schema fingerprints.

## 4. Validate browser and Linux desktop parity

```bash
cargo run --locked -p xtask -- test-ui --client browser --suite core
```

Build both the Debian package and AppImage following the
[Linux desktop build instructions](../../docs/desktop-builds.md). Launch the
compiled `xtask` directly for packaging so Cargo's library paths do not affect
the release checks. Then run the desktop suite.

```bash
cargo run --locked -p xtask -- test-ui --client desktop --suite core
```

Run the packaged application on every declared Linux/X11/Wayland combination. Fixtures
cover login, lookup, typed creation, field errors, linking, stale edits, model previews,
identity administration, history, file selection/progress and interrupted transfers.
Complete the keyboard and 200% zoom checks in both interfaces. Conduct the spec's
10-person usability evaluation separately; automated UI tests cannot replace it.

Expected: same authorized workflows and outcomes; no frontend-specific privileged API.
Desktop packages must report missing WebKitGTK dependencies or unsupported server versions
clearly, and must not cache credentials in the web application's local storage.

## 5. Validate data model composition and metadata source review

Use [the specification's terminology](spec.md#terminology): the supplied metadata model
provides definitions; the steward's process definition combines a workflow and node-level
metadata into a data model. The process-composition scenario exercises that combination.

The OpenMIS product/catalog pipeline, not the data steward, prepares the shipped artifacts.
For release-pipeline validation it fetches the pinned BAM source outside a path component
named tmp, uses a uv-managed preparation environment, and compares source inventory with
exporter output. The steward scenarios must work with the resulting supplied catalog,
without cloning a repository, running an exporter, or installing a metadata model manually.

```bash
uv run openmis-bam-prepare --source-revision 97ed0e97f6d0a257fd1654fbe2f6bc1244e44b14 --catalog v0 --output artifacts/bam-v0.bundle.json
cargo run --locked -p xtask -- scenario supplied-schema-catalog --bundle artifacts/bam-v0.bundle.json
cargo run --locked -p xtask -- scenario process-composition
cargo run --locked -p xtask -- scenario schema-proposal-review
cargo run --locked -p xtask -- scenario schema-review-bypass-and-revision-change
cargo run --locked -p xtask -- scenario approved-schema-update-and-conflicts
cargo run --locked -p xtask -- scenario second-schema-provider
```

Expected: complete source-to-bundle accounting, supplied catalog availability, and data model
composition that changes no reusable metadata definition. Inspect the workflow dependencies
and every node's metadata bindings in the published process definition; explicitly empty
bindings are allowed, and unresolved references prevent publication. Publishing the definition
does not execute the research workflow. Verify exact BAM-maintainer approval
before activating an extension; reject local-admin approvals, wrong authorities, pending or
rejected reviews, stale content/bases and unavailable verification. Preserve prior published
processes and active metadata models. Approval must not bypass native compatibility checks.
Use controlled review-provider fixtures; these scenarios do not submit real pull requests.
Idempotent reapplication and invalid/conflicting update checks still apply.
The BAM referenced date-range rule must be verified in the fixture; its absence fails this
scenario. Constructor counts in research.md are evidence to reconcile, not assumed final
export counts. No arbitrary Python is uploaded to or executed by the Rust server.

## 6. Validate complete Python and Rust APIs

```bash
cargo run --locked -p xtask -- contract validate
cargo test --locked -p openmis-client --all-features
uv run pytest -q tests/contracts/python
cargo run --locked -p xtask -- scenario sdk-parity --clients rust-async,rust-blocking,python-sync,python-async
```

The parity runner enumerates every operationId from contracts/openapi.json. Expected:
100% callable-method and scenario coverage, typed success/error handling, identical access
decisions and exact identifier/number preservation. Include models, users/groups/grants,
compatibility/handover coordination, history, cancellation, snapshots and stream transfer.
A wrapper around an unimplemented endpoint does not count as passing coverage.

## 7. Round-trip data and file compatibility

Use the patched instance and candidate profile selected in section 3 for every Java
turn, including restarts. Record both the upstream release and effective patch identities.
Include null-containing string, integer, real and timestamp arrays in history comparisons.

```bash
cargo run --locked -p xtask -- scenario roundtrip --target openbis-7.0.0
cargo run --locked -p xtask -- scenario files --size 10GiB --include-afs-lifecycle
```

Each roundtrip performs openBIS → OpenMIS → openBIS → OpenMIS transitions and compares
the complete fixture inventory, database schema fingerprints, roles, history, generated values,
relationships, immutable datasets, mutable files, snapshots and trash behavior.
Expected: zero unexplained differences, unchanged available bytes and matching access
decisions. Verify reference IDs and file availability after every transition.
The roundtrip runner owns isolated startup/shutdown for its selected release and must
not reuse another fixture's running database or storage root.

## 8. Recovery, fencing and performance

```bash
export OPENMIS_FIXTURE_CONFIG="$OPENBIS_CYCLE_CONFIG"
export OPENMIS_RECOVERY_CONTROL_MANIFEST="$PWD/fixtures/manifests/fencing-fixture.json"
cargo test --locked -p xtask --test recovery -- --test-threads=1 --nocapture
cargo run --locked -p xtask -- load --profile baseline
cargo run --locked -p xtask -- load --profile scaled --api-replicas 4
cargo run --locked -p xtask -- load --profile scaled --api-replicas 4 --terminate-one-replica
```

The registered T019 suite is `cargo test --locked -p xtask --test recovery -- --test-threads=1`.
It requires absolute `OPENMIS_FIXTURE_CONFIG` and `OPENMIS_RECOVERY_CONTROL_MANIFEST` paths, passes `--config`, `--case-report` and
`--fixture-only` explicitly, and expects unique measured evidence for each fault case.
T032 supplies actual coordinator-process crash executors and physical fencing.
They must not be skipped or replaced with canned reports. See [recovery-fixtures.md](../../docs/recovery-fixtures.md) for setup, evidence and retained-incident behavior. Production host privilege
changes are outside these fixture-only commands.

Fault points include intent persistence, participant preparation, decision recording,
each participant resolution, file publication, completion recording and response loss.
Replay identical keys, mismatched keys and expired/pruned response receipts. Expected:
one recorded outcome, no duplicate effects, no false success, and no stale owner publishing
after takeover. Outstanding prepared/file operations must block handover.

Baseline: 100k records/50 active sessions. Scaled: 1M records/500 sessions/100 operations
per second; mix 50% detail/browse, 25% typed search, 15% mutation and 10% operation/file
metadata reads. Measure transfers separately. Warm up 5 minutes, measure 20 minutes,
record cold-cache runs separately, and publish latency percentiles, errors, retries,
queue/DB saturation, prepared-transaction age, RSS and storage/network metrics.
Targets: spec SC-006/SC-013; zero lost acknowledged mutations. Do not discard failed
requests from the report to make latency results appear better.

A 10 GiB transfer must stay within the planned per-stream buffer budget; test an interrupted
stream, resumption and cancellation with another user's interactive requests in progress.

## 9. Required development checks and evidence

The engineering amendment additionally requires Q01–Q08 in
[the architecture/configuration contract](contracts/configuration.md). T013/T015/T017
add and register configuration tests and automated dependency checks; T149 runs the full
deployment matrix. These checks are planned and have not passed in the current scaffold.

Use the same built artifacts in two isolated reference deployments with independently
configured endpoints, native roots and OpenMIS-owned directories. Include spaces and
non-ASCII characters, an unrelated working directory, read-only application files and
installed desktop/SDK artifacts without their checkout. Verify configuration precedence,
invalid-setting failures, secret redaction, path containment, independent client instances
and native reference preservation. Relocate OpenMIS-owned resources through documented
configuration; do not rewrite stored native paths to pass the test. Project tools may
require a checkout but must locate it explicitly or from their own installed/script path.

The final required local/CI check command must include the architecture tests. Document
exact implemented commands and redacted results when available; the commands below alone
do not yet establish SC-017/SC-018.

```bash
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo test --locked --workspace
uv run ruff check python tools/bam_prepare tests
uv run pytest -q
cargo run --locked -p xtask -- acceptance-report
```

Integration tests fail explicitly when their declared fixture is missing. Pure unit tests
remain runnable independently. The final report records fixture manifests, contract/SDK
coverage, release artifact digests and known source provenance, tested client environments,
recovery outcomes, Q01–Q08 configuration/architecture results and measured metrics.
Only then may the 7.0.0 target move from candidate to certified compatibility status.
