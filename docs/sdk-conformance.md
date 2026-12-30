# Installed SDK conformance

The `sdk-parity` runner exercises the installed Rust async/blocking and Python
sync/async packages through their typed public methods. Its operation inventory is
read from the 96-operation OpenAPI contract. Generated Rust dispatch is checked by
`make check`; Python dispatch uses the schema embedded in the installed wheel.
A persistent process owns each client, its connection pool and its runtime.

T139 acceptance passed on all four clients: all 96 operations have successful and
typed negative responses, all G01–G14 cases passed, and all 13 installed/native boundary
checks passed. Java record, AFS, DSS and definition readback matched; physical handback
reached `legacy_active` with unchanged schemas and no unresolved prepared transactions.
The measured reports and test-log hashes are in `artifacts/acceptance/sdk-parity.json`;
the corrected Python package qualification is in `artifacts/acceptance/sdk-packages-t139.json`.
Synthetic HTTP peers are reported separately. This runner cannot certify the production
compatibility profile; multi-replica, graphical, performance and human gates remain separate.

## Prepare

First complete the [local package qualification](sdk-packages.md). Then build the
conformance driver against those exact extracted Cargo archives:

```sh
source dev/environment.sh
uv run --frozen python tools/build_sdk_driver.py \
  --packages 'artifacts/sdk packages' \
  --qualification artifacts/acceptance/sdk-packages.json \
  --output 'artifacts/sdk driver'
```

This produces a frozen Rust executable and Python driver source with checksums. It
retains the independent consumer lockfile. Neither driver imports the checkout SDK.
Select an existing, explicitly prepared isolated native file/governance fixture with
its physical-copy bindings, candidate profile, patched reference, catalogs, controlled
review authorities and compiled worker. Its executable must include SDK service
assembly. The candidate must match the compiled adapter and dependency inventory;
`tools/compatibility_setup.py` performs that check while preparing native bindings.
The catalogs must include the supplied BAM, quality, forms and files fixture models.

Bind those inputs without modifying the physical fixture:

```sh
uv run --frozen python tools/sdk_prepare.py \
  --native-settings /absolute/private/native-file-scenarios.json \
  --drivers '/absolute/artifacts/sdk driver/manifest.json' \
  --packages '/absolute/artifacts/sdk packages' \
  --installed-python '/absolute/artifacts/sdk packages/environments/python-3.14.7/bin/python' \
  --output '/absolute/artifacts/sdk prepared'
```

The preparation verifies archive/driver digests and compares every installed Python
package file against the qualified wheel. It copies the fixture executable, writes
private settings and enables explicit fixture-only access bindings, an isolated real
OIDC protocol peer and fresh read-only compatibility observations. Preserve the virtual
environment's Python entrypoint; resolving its symlink selects the base interpreter.
All paths are resolved once from the invocation directory. Existing output directories
are refused. No credentials or identity-provider tokens are written to public evidence.

## Execute and inspect

Set `OPENMIS_SDK_SETTINGS` to the absolute private settings path printed by preparation.
Use a fresh run identifier for each attempt:

```sh
export OPENMIS_SDK_SETTINGS='/absolute/artifacts/sdk prepared/settings.json'
OPENMIS_SCENARIO_CASE=sdk-operation-conformance \
OPENMIS_SCENARIO_RUN_ID=sdk-conformance-001 \
  cargo run --locked -p xtask -- scenario sdk-parity \
  --clients rust-async,rust-blocking,python-sync,python-async
```

`OPENMIS_SCENARIO_REPORT` optionally selects a fresh absolute report path. Otherwise
reports are written beneath the native fixture's configured evidence root. Execute
one scenario at a time for a physical installation. The case selectors are:

| Case | Measured scope |
| --- | --- |
| `sdk-native-records-files` | Native records, relations, lifecycle, history, file operations, physical dataset registration and all 17 administration routes |
| `sdk-native-governance` | G01–G14, supplied definitions, source decisions, approved activation, incompatible changes and preserved process revisions |
| `sdk-native-services` | Real isolated OIDC exchange/rotation/logout, fresh assessment and public handover requests |
| `sdk-operation-conformance` | All three groups plus actual unauthorized/admission responses; every operation and declared success status must be covered |
| `sdk-client-boundaries` | Actual timeout, lost-reply retry, pruned receipts, independent API instances, precise values, presence semantics, query-bound cursors and ranges |
| `access-native-roundtrip` | All 17 administration operations compared with independent native SQL, exact-key replay, native-supported attribution and Java read/edit after physical handback |
| `access-effective-permissions` | Two existing issued sessions on separate APIs through grants, memberships, disable/reenable and eight denied writes |

The registered Rust tests run both complete cases, sequentially:

```sh
cargo test --locked -p xtask --test sdk-parity -- --test-threads=1
```

The two additional native administration cases are registered separately:

```sh
cargo test --locked -p xtask --test access-administration -- --test-threads=1
```

They use the installed Rust async client for independent native comparisons. Complete
four-surface API coverage remains the `sdk-parity` suite. Fixture session selection is
explicit: it issues sessions only for existing bound native identities and never
provisions credentials or grants. Only group deletion has a native access-history
event; creation registerer fields and durable operation principals supply the other
supported attribution checks.

After a complete conformance pass, update the source inventory with actual call indices:

```sh
uv run --frozen python tools/update_operation_coverage.py \
  --conformance /absolute/evidence/conformance/case.json
cargo run --locked -p xtask -- contract validate --scope US7
```

The updater verifies actual response status, complete transport responses, typed
Problems, every declared success status and per-client operation identity. Its
`--check` mode verifies the existing inventory without changing it. The static Rust
gate checks references and structure without requiring ignored acceptance artifacts;
it does not assert that tests ran. `tools/collect_us7_evidence.py` verifies report bytes,
indexed calls, native tests, retained T139/T140 evidence and the full 42-case graphical
matrix. Retained SDK evidence requires byte-identical current SDK sources, qualified
archives and drivers. Final production acceptance remains a separate gate.

Their overall deadline comes from the explicit `scenario_timeout_seconds` setting
(30–14400 seconds). Preparation selects 7200 seconds for the combined native matrix;
`--scenario-timeout-seconds` changes it. Older settings retain the 1800-second default.
This is an external acceptance-run deadline, independent of SDK request/poll budgets
and production performance thresholds.

After both tests pass, `tools/collect_sdk_evidence.py` collects their native reports,
the actual test logs and a complete `make check` log. It refuses partial operation
coverage, missing boundary/governance checks, failed readback or handback, and failed
registered tests. Supply each report/log explicitly:

```sh
uv run --frozen python tools/collect_sdk_evidence.py \
  --conformance /absolute/evidence/conformance/case.json \
  --boundaries /absolute/evidence/boundaries/case.json \
  --required-check /absolute/logs/make-check.log \
  --conformance-test /absolute/logs/sdk-parity.log \
  --boundaries-test /absolute/logs/sdk-parity.log \
  --output artifacts/acceptance/sdk-parity.json
```

Boundary reports reference the prior read-only, checkout-hidden qualification of the
identical package archives. They also audit SDK sources and run native calls with
poisoned environment configuration. The unknown-required-variant case explicitly
injects a protocol fault into a real service response; it does not claim that response
originated unchanged from the native service.

The relay records method, route, actual HTTP status, safe response headers, body
checksums and idempotency/precondition fields. It compares each structured Problem
with the typed SDK result. Tokens, authorization headers and request bodies containing
authentication codes remain private. Local SDK errors retain their category and are
never converted into invented HTTP statuses.

Finally, the fixture attempts physical handback to Java after each scenario.
Unresolved accepted work retains its writer generation until explicit completion or
fenced recovery; a test failure never authorizes discarding that work.
Successful reports require native AS/DSS/AFS readiness, matching database schemas,
no unresolved prepared transactions and native readback appropriate to the case.
Record/file cases compare Java-visible records, AFS trees and DSS bytes; governance
cases compare all native definitions. Failed attempts and their handback evidence
remain inspectable. Missing operations, absent Problems, changed schemas, failed
readback or incomplete handback prevent a passing report.

Source review uses controlled external fixture decisions; it does not represent actual
maintainer approval. Container-dataset archive is the observed native no-op; these
cases do not qualify a physical archival backend. Compatibility assessment remains
incomplete until the separate final evidence gates are satisfied.

See [US7 acceptance](us7-acceptance.md) for combined evidence collection, the graphical
matrix, frozen-source comparisons and recovery of failed graphical attempts.
