# Acceptance evidence aggregation

`xtask acceptance-report` verifies retained observations and produces requirement
traceability. It never runs human sessions, converts missing measurements to passes,
changes task/checklist status or publishes the supported-profile manifest.

```sh
source dev/environment.sh
cargo run --locked -p xtask -- acceptance-report \
  --root "$PWD" --python "$PWD/.venv/bin/python" \
  --output "$PWD/artifacts/acceptance/readiness.json" --allow-incomplete
```

Every output must be a fresh absolute path. Omit `--allow-incomplete` to require all
gates to pass: the command still writes the actual incomplete/failed report, then exits
nonzero. Run within the locked tool environment. The Rust entry point also checks that
the executor actually wrote the requested report. Neither a successful readiness-mode
exit nor a generated JSON file means release acceptance.

## Inventory and states

[coverage.json](../tests/acceptance/coverage.json) maps every FR/NFR/SC, C01–C17,
G01–G14 and Q01–Q08 to its evidence owners: 98 entries and 15 required gates.
The validator compares this inventory with the actual normative documents. The
[operation inventory](../tests/contracts/operation-coverage.json) separately binds all
96 operations on Python sync/async and Rust async/blocking to measured success and
typed Problem calls. Static method existence cannot substitute for those calls.

Each gate/case is `passed`, `failed` or `unrun`. A missing artifact is unrun; a malformed,
changed or failing artifact is failed. Failed takes precedence over unrun when combining
outcomes. Every required gate and operation/client combination must pass for
`complete` and `compatibility_certified` to become true. Historical scoped story results
remain tied to their recorded builds. Final validation must bind the current product
sources and exact patched native reference before release can be complete.

Artifacts are bounded, strict JSON with duplicate/nonfinite values rejected. References
must resolve inside the explicit workspace and match their retained SHA-256 values.
Native case files are read independently. Historical native-format `case_passed` and
newer `state` fields have explicit format handling. Desktop package assets use paths
inside their archive: the aggregator verifies the original manifest, matching embedded
receipt and immutable package bytes instead of guessing a workspace path for each asset.

## Remaining gate formats

The existing historical summary formats are handled explicitly. Future gate producers
must retain their raw evidence and provide these observations; the aggregate command
does not manufacture them.

| Gate | Required observations |
| --- | --- |
| `performance.json` | `openmis.performance-acceptance/1`; passed state; verified reference CPU/RAM/NVMe/LAN observations and storage latency; coordinator/authorization costs; hashed full baseline/scaled warm/cold and scaled-loss load reports; actual 10 GiB interrupt/resume/cancel with another user; measured nonzero upload/download payload bounds at most 16 MiB and native readback. |
| `usability.json` | Passed state and evaluation ID; `participants` with exactly ten and `stewards` with at least one hashed `{path,sha256}` observation reference. Each observation follows the protocol template with state `observed`, anonymized unique code, common frozen build/seed, consent stored separately and both observer/scoring review. |
| `accessibility.json` | Passed state; exactly SC-007 and SC-011 check rows with `{id,state,path,sha256}`; independent underlying case IDs/states must match; all core routes reviewed and human findings resolved; the usability gate must also pass. |
| `configuration.json` | Passed state; exactly Q01–Q08 check rows with hashed matching case reports; two isolated deployments with distinct identities/endpoints/roots, identical artifacts, read-only application files, unrelated CWD, spaces/non-ASCII paths and unchanged native references. |
| `final-validation.json` | Passed state; clean setup and complete applicable quickstart command inventory with successful results/log hashes; all required checks below; exact current source inventory and reference identities. |

Human scoring uses the same ten researchers for all researcher thresholds. At least
eight must be new to OpenMIS. After the common 600-second introduction, at least nine
must create/link correctly without assistance within 300 seconds, at least nine must
find/open correctly without assistance within 60 seconds, and at least eight must rate
ease at least four of five. Durations must agree with recorded monotonic start/end times.
Steward composition/publication must take at most 900 seconds with no code and verified
workflow/BAM bindings; proposal/export must retain active metadata unchanged. See
[the observation protocol](usability/protocol.md). Blank templates and controlled
scoring-test fixtures are never actual participant evidence.

Final validation check IDs are `format`, `clippy`, `rust_tests`, `ruff`, `typing`,
`python_tests`, `architecture`, `contracts`, `native_roundtrips`, `browser_matrix`,
`desktop_matrix`, `installed_sdk_matrix`, `production_write_assembly`, and
`documentation`. Each check must reference an independently retained matching passed
case. Quickstart command entries name the command, state, exit code and hashed log.
The final source inventory binds maintained product Rust/Python/configuration/schema/UI
sources plus root manifests/locks and OpenAPI. Native identity fields retain upstream,
patch, effective server, runtime, schema, storage and adapter hashes; reference-critical
values are compared with the checked-in patch/runtime manifests.

The current user-authorized scope is local performance diagnostics; reference deployment
and participant scheduling remain unavailable. Readiness reports must retain these
unrun gates. Their existence is useful progress information and cannot authorize T150.
