---
description: "Dependency-ordered implementation tasks for OpenMIS Foundation"
---

# Tasks: OpenMIS Foundation

**Input**: [Specification](spec.md), [plan](plan.md), [research](research.md), [logical entities](data-model.md), [contracts](contracts/), and [acceptance guide](quickstart.md).

**Prerequisites**: These documents and [constitution v1.1.0](../../.specify/memory/constitution.md) govern every task. Generated 2026-12-27. No implementation completion is implied by this checklist.

**Scope**: The required implementation reference is
**`openbis-7.0.0-openmis-null-array-history-1`**: the downloaded
`openbis-release-7.0.0+1782999440.tar.gz` plus the pinned local Java patch, as selected
in [sources.lock.json](../../references/openbis/sources.lock.json). Use the
[patch manifest](../../fixtures/manifests/openbis-7.0.0-null-array-history.json) and
[patched candidate profile](../../fixtures/openbis-7.0.0/compatibility-profile.patched.json)
for all new native adapter and acceptance work. Bundled sources and patch source guide
implementation; complete Git/Software Heritage source is supplementary. Version 7.1.0
is deferred. Preserve the native schema, research meaning and storage; one application
family owns writes. Rust supplies the service and shared web/Linux UI; both SDKs cover
the complete public catalog.

**Tests**: Explicitly required by the specification’s acceptance scenarios, edge cases, evaluation conditions, SC-001–SC-018, NFR-001–NFR-004 and Q01–Q08, and by constitution II. Author behavioral tests before the corresponding implementation, observe the relevant failure, then make them pass. Missing integration dependencies are failures, not passing skips. Documentation changes receive document validation.

**Organization**: Setup → shared foundations → one phase per story in priority order → full acceptance. The default execution is sequential. Stories have independent seeded acceptance scenarios; shared service dependencies remain explicit.

**Execution status**: T001–T133 are complete (133/150). US1–US6 have scoped
acceptance receipts under `artifacts/acceptance/`; US6 covers 14 environments and
94 workflow cases, with 14 administration-unavailable checks deferred to US7.
T126–T131 add SDK contract tests and all four low-level client surfaces.
T132/T133 add bounded helpers and transfer orchestration.
T134–T141 own native administration and complete conformance acceptance. Full compatibility, load and
participant-based usability qualification remain unfinished. See
[implementation-status.md](implementation-status.md) for evidence and limitations.

**Engineering amendment (2026-12-28)**: NFR-001–NFR-004, SC-017/SC-018 and
[Q01–Q08](contracts/configuration.md) apply to all affected work. T013/T015/T017 establish
tests, dependency checks and typed configuration before application behavior. Later tasks
cover tools, clients and full relocation evidence. Existing completed setup tasks retain
their historical evidence; their scaffold configuration/examples must be reconciled in
the owning unfinished tasks. No new engineering gate is marked passed by this update.

## Format and paths

- Every work item has an unchecked box, sequential task ID, description, and concrete repository-relative file paths. Story tasks carry `[US1]`–`[US7]`.
- `[P]` marks a contiguous block of tasks that may run concurrently after the preceding work and named dependencies are complete; files are disjoint within each block. It does not authorize parallel agents or running dependent phases early.
- Paths follow plan.md: `crates/`, `python/openmis/`, `tools/bam_prepare/`, `tools/xtask/`, `tests/`, `fixtures/`, `dev/`, and `docs/`.
- `artifacts/acceptance/` contains generated evidence, not source fixtures or invented results. Register Rust/Python test files with the runners; a source file that is never executed is not passing evidence.
- Field citations use exact logical entity/field labels from the tables in data-model.md. Each listed field is bound to the linked canonical definition; the contracts define wire spellings and structural constraints. The implementer must read those definitions instead of guessing constraints from task prose.
- A task is complete only after its implementation and relevant checks pass; check its box then. Failed or unavailable gates remain unchecked with the observed reason. Existing setup helpers and downloaded binaries are inputs, not evidence that these tasks are already complete.

## Known prerequisites and contract refinement

- The local native history fix is installed and verified. All T054 executors bind
  fixture selection, patch verification and fresh observations to the compiled adapter.
  Missing/wrong patched JARs fail that reference check. Keep completed tasks' original evidence historical;
  do not relabel it as patched evidence. All later native-dependent tasks inherit
  this patched baseline and require their own measured acceptance results.
- T009/T010 are complete: the tarball and service packs are inventoried, and the packaged version check plus runtime probes establish Java 21/PostgreSQL 18.7. T011 started AS/DSS/AFS and recorded actual database/storage inventories; T012 adds seeded behavioral coverage. The local rootless engine has a single UID mapping; its runtime probes do not certify production filesystem ownership or fencing. Optional Git/Software Heritage access is not a prerequisite.
- T060: the BAM `DEFAULT_EXPERIMENT.date_range_validation` behavior is verified;
  its provenance and differential cases are retained in `fixtures/manifests/bam-v0-behaviors.json`.
- T008: the selected library/toolchain baselines passed native/WASM/desktop smoke builds; measured environment and package inventory are recorded in `fixtures/manifests/build-environment.json`.
- T080 defines optional guided-submission context and control-only provenance.
  T089 assembled server enforcement for `process_submission_context/1`; earlier
  runtimes must still reject unsupported context. Native schemas and ordinary record semantics remain unchanged.
- T144: participant-based usability evidence requires actual representative users. Automated checks cannot complete this gate.

## Phase 1: Setup

**Goal**: Create the planned Rust workspace, uv-managed Python tooling, and repeatable build/test commands.

- [X] T001 Create the workspace and crate entry points in `Cargo.toml`, `rust-toolchain.toml`, `crates/domain/Cargo.toml`, `crates/contracts/Cargo.toml`, `crates/compatibility/Cargo.toml`, `crates/coordination/Cargo.toml`, `crates/server/Cargo.toml`, `crates/sdk/Cargo.toml`, `crates/ui/Cargo.toml`, `crates/desktop/Cargo.toml`, and `tools/xtask/Cargo.toml`; use the package names and dependency baselines from plan.md, with domain code independent of transport/storage and no successful placeholder endpoints.

- [X] T002 Declare the Python SDK, BAM preparation package, typing/test dependencies, and existing Spec Kit tooling in `pyproject.toml`, `python/openmis/pyproject.toml`, and `tools/bam_prepare/pyproject.toml`; preserve the local `.venv` workflow and reproducible Spec Kit installation during uv synchronization.

- [X] T003 [P] Configure formatting, linting, type checking, and separate unit/integration commands in `rustfmt.toml`, `Makefile`, and `.github/workflows/checks.yml`; run the same checks locally and in CI and document their dependency purposes in `docs/development.md`.

- [X] T004 [P] Extend `.gitignore` and create `.dockerignore` for the actual Rust/Python/desktop build outputs, reference sources, local credentials, fixtures, and generated artifacts; keep manifests and lockfiles tracked and preserve existing ignore entries.

- [X] T005 Create isolated legacy/control/storage/identity service definitions in `dev/compose.yml` and example settings in `dev/openmis.fixture.toml`; separate participant credentials, staging, and database volumes, bind test services locally, and leave unverified release/runtime choices explicit until the reference manifest is established.

- [X] T006 Register root Rust integration suites with Cargo and Python suites with pytest in `crates/server/Cargo.toml`, `tests/support/mod.rs`, and `tests/conftest.py`; provide deterministic clocks, data seeds, and fixture discovery that fails explicitly when required services or manifests are absent.

- [X] T007 Create the `xtask` command dispatcher in `tools/xtask/src/main.rs` for the exact build, fixture, scenario, contract, UI, load, and report interfaces in quickstart.md; unimplemented subcommands must return a nonzero diagnostic until their owning tasks supply real behavior.

- [X] T008 Verify the selected dependency combination with native, WASM, and Tauri smoke builds, then freeze `Cargo.lock`, `uv.lock`, and `fixtures/manifests/build-environment.json`; reconcile any unavailable or incompatible baseline in `specs/001-openmis-foundation/research.md` and `specs/001-openmis-foundation/plan.md` before dependent work rather than silently substituting versions.

**Checkpoint**: Complete T001–T008 and record the actual relevant checks before advancing. A story-level pass is scoped to its implemented capabilities; full compatibility is certified only in T150.

---

## Phase 2: Foundational prerequisites

**Goal**: Establish a verified reference installation, shared contracts, authentication, and durable coordination before any story work. Existing download helpers do not satisfy runtime or compatibility gates.

- [X] T009 Verify the cached `references/openbis/.downloads/openbis-release-7.0.0+1782999440.tar.gz` against `references/openbis/sources.lock.json` using `tools/fetch_openbis_releases.py`; inventory the nested Java/Python/JavaScript sources and installer JAR payload, safely extract needed reference files, retain upstream licenses, and record archive/member digests, source coverage and remaining gaps in `references/openbis/api-sources.json` and `fixtures/manifests/openbis-7.0.0-source.json`. A complete Git/Software Heritage tree is optional supplementary evidence, not a completion requirement; do not infer a verified build commit from the upstream tag.

- [X] T010 Inspect the pinned release bundle's installer and available source/configuration resources, resolve the PostgreSQL 17/18 documentation conflict, and record verified Java/PostgreSQL versions, observed build identity, release bundle/installer digests, and runtime image digests in `fixtures/manifests/openbis-7.0.0-runtime.json`; complete the matching release configuration in `dev/compose.yml` and `references/openbis/README.md`. Depends on T009.

- [X] T011 Implement fixture prepare/inspect in `tools/xtask/src/fixture.rs`; align `tests/support/fixtures.py`, `tests/support/mod.rs` and their checks with the required release bundle SHA-256 and optional verified source commit, replacing the scaffold's mandatory tag-commit comparison. Start the isolated native AS/DSS/AFS deployment and inventory database-version records, all configured auxiliary databases, objects/triggers/functions/sequences, storage layouts/journals, authentication, validators, and generated behavior into `fixtures/manifests/openbis-7.0.0.json`. Missing artifact/runtime/behavioral evidence must still fail explicitly. Depends on T010. Fixture input/output, native mount and scratch roots must be explicit or derived as specified in `specs/001-openmis-foundation/contracts/configuration.md`; do not assume the checkout working directory.

- [X] T012 Implement native fixture seed and observation helpers in `tools/xtask/src/native_oracle.rs` and `fixtures/openbis-7.0.0/seed.json`; cover every inventoried entity/value/lifecycle category, custom/shared placements, ACLs, history, DSS/AFS bytes, unavailable files, snapshots, and protected types, retaining unchanged-data observations for differential comparisons. Depends on T011.

- [X] T013 Add contract serialization and negative-schema cases in `tests/contracts/wire_values.rs` and `tests/contracts/test_json_schemas.py` for all referenced OpenAPI/bundle schemas, required discriminants, exact numbers, null/absence, arrays, JSON, timestamps, ETags, errors, operation results, and rejected approval/override inputs; establish failing behavior before implementing shared wire types. Also define failing Q01/Q02/Q05/Q06 cases in `tests/configuration/loading.rs`, `tests/configuration/paths.rs` and `tests/configuration/relocation.rs` (Q03), and Q07 boundary cases in `tests/architecture/dependencies.rs`; register them with the runners before T017 implements configuration.

- [X] T014 Implement shared DTOs and lossless boundary validation in `crates/contracts/src/lib.rs`, `crates/contracts/src/values.rs`, and `crates/contracts/src/problem.rs` against `specs/001-openmis-foundation/contracts/openapi.json` and `specs/001-openmis-foundation/contracts/model-bundle.schema.json`; expose typed variants and explicit unsupported values without duplicating domain policy in clients. Depends on T013.

- [X] T015 Implement contract validation and operation ownership/coverage extraction in `tools/xtask/src/contracts.rs` and `tests/contracts/operation-coverage.json`; enumerate all 96 operations, validate schema references and result mappings, permit explicit story-scoped checks, and make full-release validation fail for any missing handler, client method, or positive/negative case. Implement dependency-boundary checks in `tools/xtask/src/architecture.rs`, document allowed dependencies in `docs/architecture.md`, and wire checks into `Makefile` and `.github/workflows/checks.yml`; enforce Q07 and review first-party deployment constants for Q08.

- [X] T016 Create control-only migrations in `crates/coordination/migrations/0001_control.sql` and database initialization in `crates/coordination/src/control.rs`; implement installation state in `crates/coordination/src/installation.rs` with separate connection/credential ownership and rejection of migration attempts against a legacy database. Canonical fields in [data-model.md](data-model.md#openmis-operational-records): `Installation.id`, `Installation.release manifest`, `Installation.active family`, `Installation.epoch`, `Installation.mode`.

- [X] T017 Implement serve/worker configuration, read-only startup, health/capability handlers, structured redacted tracing, typed problem responses, and bounded connection/request budgets in `crates/server/src/main.rs`, `crates/server/src/config.rs`, and `crates/server/src/http/mod.rs`; advertise only implemented and verified operations/capabilities. Implement the typed configuration and path contract in `crates/server/src/config.rs` and `crates/server/src/config/paths.rs`: deterministic precedence, explicit bases, injected settings, root/overlap/permission validation and secret-safe failures before admission. Reconcile `dev/openmis.fixture.toml`, `dev/reference.env.example` and startup scripts with file-relative paths and configurable roots; no implicit checkout or developer-path fallback. Pass the applicable T013 tests before completion.

- [X] T018 [P] Add authentication and effective-access boundary tests in `tests/contracts/auth.rs` for provider identity mapping, session expiry/revocation, CSRF, restricted resources/results, and denial of implicit first-login administrator access.

- [X] T019 [P] Add state-transition, idempotency, cancellation, publication, and stale-owner fault scenarios in `tests/recovery/coordinator.rs` and `tests/recovery/fencing.rs`, covering C06–C13 and same-key replays after response pruning; use fixture participants and controlled fault injection.

- [X] T020 Implement established OIDC/LDAP integrations and native identity/group/scope lookup in `crates/server/src/auth/providers.rs` and `crates/compatibility/src/openbis_7_0/access.rs`; preserve configured matching and effective authorization and report unsupported required identity providers. Canonical fields in [data-model.md](data-model.md#canonical-entities): `Identity/group/grant.native identity`, `Identity/group/grant.memberships`, `Identity/group/grant.role`, `Identity/group/grant.scope`, `Identity/group/grant.validity`. Depends on T018.

- [X] T021 Implement reusable authorization and non-disclosing resource checks in `crates/domain/src/authorization.rs`; re-evaluate native permissions at reads and commit boundaries, including project/group settings, internal definitions, revoked access, relationship targets, and file ownership. Depends on T020.

- [X] T022 Implement persisted session lifecycle and all authentication routes in `crates/server/src/auth/sessions.rs`, `crates/server/src/http/auth.rs`, and `crates/coordination/migrations/0002_sessions.sql`; support secure cookie/CSRF and bearer flows without recording credentials in operation payloads or logs. Canonical fields in [data-model.md](data-model.md#openmis-operational-records): `Session.id`, `Session.mapped identity`, `Session.expiry`, `Session.provider`, `Session.revocation state`. Depends on T021.

- [X] T023 Implement durable request identity, allocated result IDs, replay lookup, response pruning, and permanent idempotency tombstones in `crates/coordination/src/operation.rs`; enforce the operation state machine and principal visibility with locked precondition checking after replay resolution. Canonical fields in [data-model.md](data-model.md#openmis-operational-records): `Operation.id`, `Operation.principal`, `Operation.idempotency key`, `Operation.request identity`, `Operation.targets`, `Operation.state`, `Operation.result`. Depends on T019.

- [X] T024 Implement participant persistence, PostgreSQL prepare/resolve, and the ordinary-transaction immutable decision log in `crates/coordination/src/participant.rs` and `crates/coordination/src/decision.rs`; inventory configured legacy participants and enforce prepared-transaction admission capacity. Canonical fields in [data-model.md](data-model.md#openmis-operational-records): `Participant.operation`, `Participant.resource`, `Participant.transaction ID`, `Participant.preparation/resolution state`. Canonical fields in [data-model.md](data-model.md#openmis-operational-records): `Decision.operation`, `Decision.commit/abort`, `Decision.decided time`, `Decision.fencing epoch`. Depends on T023.

- [X] T025 Implement generation-scoped database role/session fencing and verified storage-writer exclusion in `crates/coordination/src/fencing.rs` and `tools/xtask/src/fencing.rs`; keep host privilege changes outside the public API, verify every participant before ownership transfer, and preserve unresolved prepared work on failed fencing. Depends on T024.

- [X] T026 Implement durable staged-storage preparation, decision replay, publication and abort cleanup in `crates/coordination/src/storage_participant.rs`; retain recoverable path/version/trash intent outside committed legacy roots and require verified current ownership for every publication. Depends on T025.

- [X] T027 Implement the durable mutation orchestration and fenced restart recovery in `crates/coordination/src/coordinator.rs` and `crates/coordination/src/recovery.rs`; persist intent before effects, resolve all resources before completion, retain ambiguous outcomes as recovering, and never reverse an existing commit decision. Depends on T026.

- [X] T028 Implement coordinated read/version permits and resource publication barriers in `crates/coordination/src/publication.rs`; cover record, history, relationship, search, and download consumers with bounded wait/unavailable outcomes and pinned committed file versions. Depends on T027.

- [X] T029 Implement durable jobs, bounded queues, lease/epoch-aware claims, progress, and worker dispatch in `crates/coordination/src/jobs.rs` and `crates/server/src/worker.rs`; reclaim only after enforced fencing and expose backpressure without process-local authoritative state. Canonical fields in [data-model.md](data-model.md#openmis-operational-records): `Job.operation`, `Job.owner lease`, `Job.epoch`, `Job.attempt`, `Job.progress`. Depends on T028.

- [X] T030 Implement list/get/cancel operation routes in `crates/server/src/http/operations.rs` with 202/status-location semantics, typed completed/failed/pruned results, principal-scoped access, and truthful too-late cancellation. Depends on T029.

- [X] T031 Implement the shared Leptos route shell, login, session/capability negotiation, transport interface, accessible controls, and operation status view in `crates/ui/src/app.rs`, `crates/ui/src/transport.rs`, and `crates/ui/src/pages/login.rs`; serve the static bundle from `crates/server/src/http/assets.rs` and expose the same documented public API to future desktop transport. Load deployment endpoints/bootstrap settings at runtime and resolve packaged/external assets through the configuration contract; no source-checkout dependency or rebuilt bundle is required for a different endpoint.

- [X] T032 Run the contract/auth/coordinator suites, including real fixture participant crashes and failed fences, and record results in `artifacts/acceptance/foundation.json`; verify control/legacy isolation, credentials, bounded resource behavior, and no success on partial publication before enabling story-specific mutations. Depends on T030, T031. Run the foundational configuration and architecture cases Q01/Q02/Q05/Q06/Q07/Q08 as applicable, recording incomplete client/relocation cases explicitly for T149.

**Checkpoint**: Complete T009–T032 and record the actual relevant checks before advancing. A story-level pass is scoped to its implemented capabilities; full compatibility is certified only in T150.

---

## Phase 3: User Story 1 — Existing database compatibility (P1; first implementation increment)

**Goal**: Read and mutate the pinned native database and perform controlled bidirectional handover while preserving existing research data and files.

**Independent test**: On the seeded 7.0.0 installation, inspect without persistent changes, compare authorized reads, perform supported record mutations, hand back to openBIS, edit natively, and return to OpenMIS with identical identifiers, meaning, history, permissions, and existing file bytes. Reject unsupported profiles and incomplete fencing. Later file/model features add their own acceptance cases before full product certification.

Behavioral test tasks precede implementation; write the specified cases before adding the behavior they exercise. Contract refinement, where present, precedes those test definitions.

- [X] T033 [P] [US1] Add read-only inventory, value/placement/history/file preservation, and unsupported-profile cases C01/C04/C16 in `tests/compatibility/native_reads.rs`; compare against native oracle observations rather than adapter-generated expectations.

- [X] T034 [P] [US1] Add both-direction handover, outgoing restart, external mutator, and interrupted/reversed transition cases C14/C15 in `tests/compatibility/handover.rs`; prove SQL and filesystem writes are fenced, including residual sessions.

- [X] T035 [P] [US1] Add native create/update/link/delete/restore and round-trip cases C02/C03 in `tests/compatibility/record_roundtrip.rs`; include preserved untouched records, denied edits, generated identifiers, native history, and repeating the cycle after legacy edits.

- [X] T036 [US1] Implement organizational entity rules and mapping in `crates/domain/src/entities/organization.rs` and `crates/compatibility/src/openbis_7_0/organization.rs`, preserving scoped native identity and ownership. Canonical fields in [data-model.md](data-model.md#canonical-entities): `Space.id`, `Space.code`, `Space.description`, `Space.revision`, `Space.attribution`. Canonical fields in [data-model.md](data-model.md#canonical-entities): `Project.id`, `Project.space`, `Project.code`, `Project.description`, `Project.revision`.

- [X] T037 [US1] Implement research entity rules and placement/value mapping in `crates/domain/src/entities/research.rs` and `crates/compatibility/src/openbis_7_0/research.rs`, including shared objects and custom types. Canonical fields in [data-model.md](data-model.md#canonical-entities): `Collection/experiment.id`, `Collection/experiment.project`, `Collection/experiment.type`, `Collection/experiment.properties`, `Collection/experiment.lifecycle`. Canonical fields in [data-model.md](data-model.md#canonical-entities): `Object/sample.id`, `Object/sample.code`, `Object/sample.placement`, `Object/sample.type`, `Object/sample.properties`, `Object/sample.revision`.

- [X] T038 [US1] Implement dataset metadata, owner, storage identity, availability, and native status mapping in `crates/domain/src/entities/dataset.rs` and `crates/compatibility/src/openbis_7_0/datasets.rs`. Canonical fields in [data-model.md](data-model.md#canonical-entities): `Dataset.id`, `Dataset.type`, `Dataset.properties`, `Dataset.owner`, `Dataset.storage identity`, `Dataset.status`.

- [X] T039 [US1] Implement native type/property/assignment/vocabulary/behavior readers in `crates/compatibility/src/openbis_7_0/definitions.rs` and shared definition types in `crates/domain/src/metadata/definitions.rs`; derive required behavior capabilities from verified native rules. Canonical fields in [data-model.md](data-model.md#metadata-model-entities): `Entity type.kind`, `Entity type.code`, `Entity type.descriptions`, `Entity type.ancestry`, `Entity type.generated behavior`, `Entity type.metadata`. Canonical fields in [data-model.md](data-model.md#metadata-model-entities): `Property definition.code`, `Property definition.datatype`, `Property definition.multiplicity`, `Property definition.unit`, `Property definition.reference/vocabulary target`, `Property definition.metadata`. Canonical fields in [data-model.md](data-model.md#metadata-model-entities): `Property assignment.owner type`, `Property assignment.property code`, `Property assignment.required`, `Property assignment.section/order/visibility`. Canonical fields in [data-model.md](data-model.md#metadata-model-entities): `Vocabulary/term.code`, `Vocabulary/term.labels`, `Vocabulary/term.description`, `Vocabulary/term.official status`, `Vocabulary/term.ordinal`, `Vocabulary/term.URL metadata`. Canonical fields in [data-model.md](data-model.md#metadata-model-entities): `Behavior reference.identity`, `Behavior reference.validation/dynamic/generation kind`, `Behavior reference.source`, `Behavior reference.required capability`.

- [X] T040 [US1] Implement fixture-backed native validation, generated-value, internal-type, uniqueness, ancestry, and reference rules in `crates/domain/src/metadata/validation.rs` and `crates/compatibility/src/openbis_7_0/behaviors.rs`; block an affected write when required behavior has no verified equivalent. Depends on T039.

- [X] T041 [US1] Implement authorized canonical listing/detail queries and revision calculation in `crates/compatibility/src/openbis_7_0/records.rs`; preserve null/empty, numeric, date/time, JSON/array and lifecycle distinctions and honor publication permits. Depends on T036, T037, T038, T040.

- [X] T042 [US1] Implement verified native ID allocation, record creation/update, locked revision checks, and native attribution in `crates/compatibility/src/openbis_7_0/mutations.rs`; execute through coordinator participants and recheck permissions and model constraints before the decision. Depends on T041.

- [X] T043 [US1] Implement semantic-reference versus provenance relation validation, queries, creation, and removal in `crates/domain/src/relations.rs` and `crates/compatibility/src/openbis_7_0/relations.rs`. Canonical fields in [data-model.md](data-model.md#canonical-entities): `Relation.id`, `Relation.kind`, `Relation.source`, `Relation.target`, `Relation.property code when applicable`. Depends on T042.

- [X] T044 [US1] Implement verified native record deletion, restoration, and dataset lifecycle actions in `crates/compatibility/src/openbis_7_0/lifecycle.rs`; preserve linked/protected-record rules and reject unsupported transitions without guessing native enum values. Depends on T043.

- [X] T045 [US1] Implement native history reading/appending and transaction attribution in `crates/compatibility/src/openbis_7_0/history.rs`, keeping denied/failed mutations out of successful change history. Canonical fields in [data-model.md](data-model.md#canonical-entities): `History entry.native identity`, `History entry.entity`, `History entry.actor`, `History entry.time`, `History entry.change`, `History entry.provenance`. Depends on T044.

- [X] T046 [US1] Implement DSS/AFS committed-layout, auxiliary-database, storage-identity, and version-pinned read adapters in `crates/compatibility/src/openbis_7_0/storage.rs`; preserve unavailable/external/archive references and keep Java mutators offline during OpenMIS ownership. Depends on T045.

- [X] T047 [US1] Implement manifest-based compatibility assessment and unsupported-state diagnostics in `crates/compatibility/src/assessment.rs`; check release artifact/runtime/database/storage identity, known source provenance, required behavior/services, and residual material state without changing the inspected installation. Report an unverified source commit as null; its absence alone does not reject a fully evidenced artifact-based profile. Depends on T046.

- [X] T048 [US1] Implement persistent handover transitions and verified operator-evidence checks in `crates/coordination/src/handover.rs` and fixture orchestration in `tools/xtask/src/handover.rs`; require settled transactions/journals/queues, transfer ownership only after fencing, and invalidate derived search state on legacy return. Depends on T047.

- [X] T049 [US1] Implement list/create/get/update/delete/restore/lifecycle entity routes and relation/history routes in `crates/server/src/http/entities.rs`, `crates/server/src/http/relations.rs`, and `crates/server/src/http/history.rs`; preserve conditional/retry semantics and typed asynchronous outcomes. Depends on T048.

- [X] T050 [US1] Implement read-only type/property/vocabulary routes in `crates/server/src/http/definitions.rs` against the native readers; include source-supported paging and permission checks needed by guided forms. Depends on T049.

- [X] T051 [US1] Implement compatibility assessment and handover routes in `crates/server/src/http/compatibility.rs`; public requests coordinate evidence and never execute caller-provided host commands. Depends on T050.

- [X] T052 [US1] Implement existing dataset-file listing and ranged downloads in `crates/server/src/http/dataset_files.rs`; recheck canonical authorization, pin committed versions, and report unavailable content without false download success. Depends on T051.

- [X] T053 [US1] Implement compatibility, handover, and recovery guidance screens in `crates/ui/src/pages/compatibility.rs` and `crates/ui/src/pages/handover.rs`; display actual blockers, required operator steps, and verified transition state. Depends on T052.

- [X] T054 [US1] Implement and run fixture verify-read-only and record roundtrip scenarios in `tools/xtask/src/scenarios/compatibility.rs`, storing native before/after evidence and unimplemented capability exclusions in `artifacts/acceptance/us1.json`; select `fixtures/openbis-7.0.0/compatibility-profile.patched.json`, verify the installed AS/DSS JAR copies against `fixtures/manifests/openbis-7.0.0-null-array-history.json`, and bind fresh observations to that exact patched build. Reject missing/mismatched patch identity, cover nullable arrays of all four native kinds, and pass the story tests before advertising the verified core slice. Depends on T053.

  Status 2026-12-28: complete. All nine story groups and 30 native cases pass on a
  freshly prepared patched fixture, including two bidirectional cycles, permission
  checks, mutations, nullable arrays, unsupported installations and physical handover
  with interruption and unresolved-work cases. The seven measured US1 receipts issue
  a separate core-record profile; ordinary controller activation passed in both
  directions without the unqualified fixture exception. Final `make check` passed
  (108 Rust tests and 701 Python tests). See
  [acceptance evidence](../../artifacts/acceptance/us1.json) and
  [scenario instructions](../../docs/native-compatibility-scenarios.md).
  This qualifies `native.records` only; full product acceptance remains T150.

**Checkpoint**: Complete T033–T054 and record the actual relevant checks before advancing. A story-level pass is scoped to its implemented capabilities; full compatibility is certified only in T150.

---

## Phase 4: User Story 2 — Compose data models and review metadata extensions (P1)

**Goal**: Supply verified reusable metadata definitions, let stewards compose workflows with node metadata, and enforce source-maintainer review for metadata changes.

**Independent test**: From the supplied BAM catalog, publish a workflow with explicit node bindings, draft/export a missing-field proposal without activating it, reject every bypass, then activate only the exact compatible candidate approved by all affected authorities. Keep previous process revisions and records unchanged; exercise the second provider and G01–G14.

Behavioral test tasks precede implementation; write the specified cases before adding the behavior they exercise. Contract refinement, where present, precedes those test definitions.

- [X] T055 [P] [US2] Add independent inventory/export reconciliation, schema validation, ancestry/units/arrays/reference preservation, and missing-rule/omission cases in `tests/contracts/test_bam_prepare.py`; exercise exporter partial failures and source paths containing a tmp component.

- [X] T056 [P] [US2] Add G01–G14, raw-bundle bypass, candidate/resource revision, stale preview, atomic activation, and process immutability tests in `tests/contracts/schema_governance.rs` and `tests/compatibility/metadata_models.rs` using controlled source-review evidence.

- [X] T057 [P] [US2] Add steward catalog/composition/proposal/export scenarios in `tests/ui/processes.rs`; assert no package-preparation step, inspect every node binding, and retain edits on failures with the normative product terminology.

- [X] T058 [US2] Fetch the pinned BAM v0.20.0 source outside tmp path components and implement independent source inventory plus strict upstream-export reconciliation in `tools/bam_prepare/src/bam_prepare/inventory.py` and `tools/bam_prepare/src/bam_prepare/export.py`; record source revision, licenses, skipped symbols, and runtime accounting in `fixtures/manifests/bam-v0.json`. Make input/export/scratch roots explicit, isolate the upstream tmp-component exclusion in this preparation adapter with a corrective diagnostic, and add its Q08 regression case to `tests/metadata/test_bam_inventory.py`; never embed a machine-specific workaround path.

- [X] T059 [US2] Implement declarative bundle normalization and the `openmis-bam-prepare` CLI in `tools/bam_prepare/src/bam_prepare/normalize.py` and `tools/bam_prepare/src/bam_prepare/__main__.py`, with Rust bundle parsing in `crates/domain/src/metadata/bundle.rs`; preserve source-to-definition mappings and enforce `specs/001-openmis-foundation/contracts/model-bundle.schema.json`. Canonical fields in [data-model.md](data-model.md#metadata-model-entities): `Metadata model bundle.format version`, `Metadata model bundle.package ID`, `Metadata model bundle.generation`, `Metadata model bundle.release`, `Metadata model bundle.source commit`, `Metadata model bundle.adapter version`. Depends on T058.

- [X] T060 [US2] Locate and verify DEFAULT_EXPERIMENT.date_range_validation behavior against the pinned native fixture, implement its equivalent in `crates/compatibility/src/openbis_7_0/bam_behaviors.rs`, and record rule provenance plus differential cases in `fixtures/manifests/bam-v0-behaviors.json`; unresolved behavior keeps BAM activation and this task blocked. Depends on T059.

- [X] T061 [US2] Implement metadata bundle dependency/reference/namespace/ancestry/type validation in `crates/domain/src/metadata/semantic_validation.rs`; reconcile all declared/effective definitions, required behaviors and source counts, reject omissions, and keep source metadata distinct from approval evidence. Depends on T060.

- [X] T062 [US2] Create an independently defined provider fixture and authoritative review policy in `fixtures/metadata/second-provider.bundle.json` and `fixtures/metadata/review-policies.json`; prove the same bundle, catalog, and review interfaces work without BAM-specific assumptions. Depends on T061.

- [X] T063 [US2] Implement trusted catalog loading, immutable release storage, definition retrieval, and authority policy in `crates/domain/src/catalog.rs`, `crates/server/src/catalog.rs`, and `crates/coordination/migrations/0019_metadata_governance.sql`; distinguish preserved native definitions from supplied approved catalog baselines. Canonical fields in [data-model.md](data-model.md#catalog-processes-and-review): `Metadata model catalog entry.provider`, `Metadata model catalog entry.source repository/revision`, `Metadata model catalog entry.digest`, `Metadata model catalog entry.generation`, `Metadata model catalog entry.compatibility`, `Metadata model catalog entry.authority policy`. Depends on T062.

- [X] T064 [US2] Implement workflow nodes, metadata bindings, graph validation, and resolved data-model composition in `crates/domain/src/process.rs`; use the canonical logical fields and the wire-level inputs/outputs/required_properties/depends_on definitions without introducing an execution engine. Canonical fields in [data-model.md](data-model.md#catalog-processes-and-review): `Process definition.id`, `Process definition.workspace`, `Process definition.purpose`, `Process definition.revision`, `Process definition.pinned catalog entries`, `Process definition.workflow nodes and bindings`. Canonical fields in [data-model.md](data-model.md#catalog-processes-and-review): `Process step (workflow node).id`, `Process step (workflow node).instructions`, `Process step (workflow node).roles`, `Process step (workflow node).input/output type refs`, `Process step (workflow node).required existing properties`, `Process step (workflow node).predecessor steps`. Canonical fields in [data-model.md](data-model.md#catalog-processes-and-review): `Data model (logical composition).process definition revision and resolved metadata model revisions`. Depends on T063.

- [X] T065 [US2] Implement process draft/update/publish and immutable historical revision storage in `crates/server/src/services/processes.rs`; resolve approved pinned definitions at publication, allow pending additions only in draft preview, preserve old revisions on catalog changes, and reject hidden metadata-definition changes. Depends on T064.

- [X] T066 [US2] Implement inactive proposal versions, canonical candidate identity, inherited authority derivation, and audit snapshots in `crates/domain/src/proposal.rs` and `crates/server/src/services/proposals.rs`; separate content/base candidate_revision from resource revision/ETag as specified in data-model.md under Catalog, processes and review. Canonical fields in [data-model.md](data-model.md#catalog-processes-and-review): `Metadata model proposal.id`, `Metadata model proposal.revision`, `Metadata model proposal.bases`, `Metadata model proposal.candidate bundle/digest`, `Metadata model proposal.rationale`, `Metadata model proposal.derived authorities`, `Metadata model proposal.status`. Depends on T065.

- [X] T067 [US2] Implement configured trusted repository/maintainer verification, review policy revisions, and required freshness/revocation checks in `crates/server/src/review/authority.rs` and `crates/server/src/review/verifier.rs`; require every affected source authority, reject self-attested approvals, and preserve existing approved work during verification outages. Canonical fields in [data-model.md](data-model.md#catalog-processes-and-review): `Review evidence.authority`, `Review evidence.reviewer`, `Review evidence.decision`, `Review evidence.exact digest/bases`, `Review evidence.source reference`, `Review evidence.verification/policy revision`. Depends on T066.

- [X] T068 [US2] Implement human-readable diffs and source-compatible contribution artifact export in `crates/server/src/review/package.rs`; include exact candidate/base identities and submission instructions without sending messages or creating external submissions. Depends on T067.

- [X] T069 [US2] Implement approved-source-only metadata previews with existing-record impact analysis in `crates/domain/src/metadata/preview.rs` and `crates/server/src/services/model_preview.rs`; reject incompatible removals/constraints and distinguish no-op reapplication from changes. Canonical fields in [data-model.md](data-model.md#metadata-model-entities): `Metadata model preview.approved catalog/proposal source`, `Metadata model preview.current revision`, `Metadata model preview.changes`, `Metadata model preview.impacts`, `Metadata model preview.blockers`, `Metadata model preview.expiry`. Depends on T068.

- [X] T070 [US2] Implement atomic native metadata activation and immutable catalog/provenance publication in `crates/compatibility/src/openbis_7_0/model_mutations.rs` and `crates/server/src/services/model_apply.rs`; recheck authority evidence, candidate/bases, preview revision, permissions, and native integrity before the irreversible decision. Canonical fields in [data-model.md](data-model.md#metadata-model-entities): `Metadata model application.source`, `Metadata model application.actor`, `Metadata model application.operation`, `Metadata model application.decided/applied time`, `Metadata model application.native revision`. Depends on T069.

- [X] T071 [US2] Implement catalog and metadata-model list/detail/export/preview/apply/application-history routes in `crates/server/src/http/catalog.rs` and `crates/server/src/http/models.rs`; enforce server-side approved-source selection on every activation path. Depends on T070.

- [x] T072 [US2] Implement process list/create/get/update/historical-revision/publish routes in `crates/server/src/http/processes.rs`, using durable operations and conditional requests for changes. Depends on T071.

- [x] T073 [US2] Implement proposal list/create/get/update/review-package/review-check routes in `crates/server/src/http/proposals.rs`; preserve resource revision audit access and return only verified review facts. Depends on T072.

- [x] T074 [US2] Implement supplied metadata-model discovery and definition inspection in `crates/ui/src/pages/schemata.rs`; show source/version/authority and usable prepared definitions without requiring native activation merely to inspect them. Depends on T073.

- [x] T075 [US2] Implement the data-model editor in `crates/ui/src/pages/processes.rs` and `crates/ui/src/components/workflow.rs`; expose workflow structure, node bindings, roles, draft/published state, and explicit revision selection using approved definitions. Depends on T074.

- [x] T076 [US2] Implement the metadata extension editor, source-review package download, evidence references, decisions, and revision history in `crates/ui/src/pages/schema_proposals.rs`; keep pending definitions inactive and prevent local approval controls from implying source authority. Depends on T075.

- [x] T077 [US2] Implement model status, approved-source diffs, impacts, governance blockers, activation progress, and application history in `crates/ui/src/pages/models.rs` and `crates/ui/src/pages/model_preview.rs`. Depends on T076.

- [x] T078 [US2] Package the verified BAM and second-provider catalog artifacts through `tools/xtask/src/catalog.rs` and `dev/catalog/manifest.json`; make the supported BAM definitions available on a clean installation and verify catalog digests/provenance before loading. Depends on T077.

- [X] T079 [US2] Implement and run supplied-schema-catalog, process-composition, schema-proposal-review, schema-review-bypass-and-revision-change, approved-schema-update-and-conflicts, and second-schema-provider scenarios in `tools/xtask/src/scenarios/governance.rs`; record native round trips, G01–G14 and process-binding evidence in `artifacts/acceptance/us2.json`. Depends on T078.

**Checkpoint**: Complete T055–T079 and record the actual relevant checks before advancing. A story-level pass is scoped to its implemented capabilities; full compatibility is certified only in T150.

---

## Phase 5: User Story 3 — Guided research forms (P1)

**Goal**: Provide accessible browser creation/editing with metadata and process-aware guidance and truthful durable-save state.

**Independent test**: With a preconfigured approved process fixture, create a project, collection and typed object, edit and link it; reject invalid inputs without losing entered values, preserve unrelated fields, and complete all required actions by keyboard and at 200% zoom.

Behavioral test tasks precede implementation; write the specified cases before adding the behavior they exercise. Contract refinement, where present, precedes those test definitions.

- [X] T080 [US3] Define the currently missing optional process/node submission context in `specs/001-openmis-foundation/contracts/openapi.json`, `specs/001-openmis-foundation/contracts/api-semantics.md`, and `specs/001-openmis-foundation/data-model.md`; bind guided submissions to a published process revision and node with server-side authorization/validation, retain context only in the control store, preserve ordinary native record operations, and extend constraint citations and contract cases before implementing dependent forms.

- [X] T081 [P] [US3] Add form metadata/value mapping, required/generated/reference field, and null/absence round-trip cases in `tests/contracts/form_view_models.rs`, including process-bound extra required information without weakening source constraints.

- [X] T082 [P] [US3] Add create/edit/link, recoverable validation, duplicate-submit, keyboard/focus/zoom, long-label and empty/loading scenarios in `tests/ui/record_forms.rs` against an approved seeded process; write these before implementing the form screens.

- [X] T083 [US3] Implement typed presentation/view-model derivation in `crates/ui/src/forms/model.rs`; combine canonical definitions with selected process-node bindings and expose native labels, sections, help, units, choices, generated fields, and valid placement options.

- [X] T084 [US3] Implement accessible typed field widgets in `crates/ui/src/forms/fields.rs`; preserve precision and missing/null/empty distinctions, handle arrays/JSON/dates/Unicode, and obtain authorized vocabulary/reference choices from public endpoints. Depends on T083.

- [X] T085 [US3] Implement editing-session input retention, stable submission keys, operation polling, field errors and pending/success/failure/conflict state in `crates/ui/src/forms/save.rs`; do not clear inputs on recoverable failures or report success for accepted/recovering operations. Depends on T084.

- [X] T086 [US3] Implement workspace/placement selection and actionable empty states in `crates/ui/src/pages/workspace.rs`; include shared/space/project/collection placement and authorized space/project creation. Depends on T085.

- [X] T087 [US3] Implement create/edit/detail routes in `crates/ui/src/pages/record_new.rs`, `crates/ui/src/pages/record_edit.rs`, and `crates/ui/src/pages/record_detail.rs`; use shared forms and show location, identifiers, attribution, and permitted relationships. Depends on T086.

- [X] T088 [US3] Implement semantic-reference versus parent/child linking and contextual return navigation in `crates/ui/src/components/relations.rs`; validate targets without disclosing inaccessible records. Depends on T087.

- [X] T089 [US3] Implement the defined process/node submission context in `crates/contracts/src/process_context.rs`, `crates/ui/src/forms/process_binding.rs`, `crates/server/src/services/process_guidance.rs`, and `crates/coordination/migrations/0027_process_context.sql`; retain pinned bindings in the control store and enforce approved references and process-required inputs at the server commit boundary without altering the native database schema. Replace the unsupported-context guards and advertise `process_submission_context/1` only when enforcement is assembled. Canonical fields in [data-model.md](data-model.md#openmis-operational-records): `Process submission.process revision`, `Process submission.node`, `Process submission.binding role`, `Process submission.metadata type binding`, `Process submission.entity`, `Process submission.entity revision`, `Process submission.operation`, `Process submission.actor`, `Process submission.time`. Publication and recovery follow [guided submission semantics](contracts/api-semantics.md#guided-record-submissions). Depends on T080, T088.

- [X] T090 [US3] Run guided form scenarios in the browser through `tools/xtask/src/scenarios/forms.rs` and record results in `artifacts/acceptance/us3.json`; verify creation/edit/link behavior, authorized input retention, keyboard/zoom, and native data preservation. Depends on T089.

**Checkpoint**: Complete T080–T090 and record the actual relevant checks before advancing. A story-level pass is scoped to its implemented capabilities; full compatibility is certified only in T150.

---

## Phase 6: User Story 4 — Search, relationships, and files (P2)

**Goal**: Provide authorized typed search and complete immutable-dataset/mutable-file workflows with resumable bounded transfers.

**Independent test**: From seeded similar-name and restricted records, search/page/navigate, upload and download exact bytes, interrupt/resume/cancel transfers, then exercise mutable file move/replace/trash/restore and snapshots across handover. Preserve availability distinctions and native history.

Behavioral test tasks precede implementation; write the specified cases before adding the behavior they exercise. Contract refinement, where present, precedes those test definitions.

- [X] T091 [P] [US4] Add typed filter, bounded-expression, cursor-generation, paging, index-readiness, and canonical-authorization cases in `tests/contracts/search.rs`; include absent/null semantics and revoked permissions after indexing.

- [X] T092 [P] [US4] Add multi-file/empty-file chunk assignment, duplicate/conflicting chunks, checksums, resume/expiry/cancellation, incomplete finalize and range cases in `tests/contracts/transfers.rs`; assert exact bytes and no duplicate publication. Include immutable staged process context, rejection on file-only targets, final-registration revalidation and absence of published submission provenance before successful registration. Provider withdrawal must preserve submissions through existing published processes pinned to the approved release; current permissions and native compatibility still govern finalization.

- [X] T093 [P] [US4] Add native AFS/DSS distinction, file-version/trash/snapshot round trips and storage crash cases C05/C12 in `tests/compatibility/files.rs` and `tests/recovery/files.rs`; verify immutable dataset protection and stable snapshot bytes.

- [X] T094 [P] [US4] Add search/navigation/file-selection/progress/unavailable-content and interruption scenarios in `tests/ui/search_files.rs`; share scenario definitions with the later desktop runner.

- [X] T095 [US4] Implement typed predicates, bounded expression validation, allowlisted sort and stable keyset cursors in `crates/domain/src/search.rs` and `crates/server/src/search/cursor.rs` according to api-semantics.md.

- [X] T096 [US4] Implement control-store projections, completed-operation updates, canonical predicate/access rechecks, and legacy-return generation invalidation/rebuild in `crates/server/src/search/projection.rs` and `crates/coordination/migrations/0028_search.sql`; expose readiness without asserting incomplete results are complete. Canonical fields in [data-model.md](data-model.md#openmis-operational-records): `Search projection.entity ID`, `Search projection.typed searchable fields`, `Search projection.source revision`, `Search projection.index generation`. Depends on T095.

- [X] T097 [US4] Implement search_entities and integrate typed listing filters in `crates/server/src/http/search.rs` and `crates/server/src/http/entities.rs`; retain query-bound cursors, authorized context, and explicit rebuild/unavailable states. Depends on T096.

- [X] T098 [US4] Implement mutable file/directory and snapshot rules in `crates/domain/src/files.rs` and `crates/domain/src/snapshots.rs`, resolving native lifecycle/version semantics through the verified adapter. Canonical fields in [data-model.md](data-model.md#canonical-entities): `Entity file/directory.id`, `Entity file/directory.owner`, `Entity file/directory.logical path`, `Entity file/directory.storage reference`, `Entity file/directory.version`, `Entity file/directory.status`. Canonical fields in [data-model.md](data-model.md#canonical-entities): `Snapshot.id`, `Snapshot.owner`, `Snapshot.label`, `Snapshot.file-version manifest`, `Snapshot.attribution`. Depends on T097.

- [X] T099 [US4] Implement verified native directory, metadata, move/rename/copy, replacement, trash/restore/purge and snapshot operations in `crates/compatibility/src/openbis_7_0/afs.rs`; coordinate every configured database/storage participant and retain native history and committed layout. Depends on T098.

- [X] T100 [US4] Implement transfer manifests, state transitions, global chunk numbering, durable progress and ownership in `crates/domain/src/transfer.rs`, `crates/server/src/services/transfers.rs`, and `crates/coordination/migrations/0031_transfers.sql`. Canonical fields in [data-model.md](data-model.md#openmis-operational-records): `Transfer.id`, `Transfer.principal`, `Transfer.owner entity`, `Transfer.chunks`, `Transfer.size`, `Transfer.staging location`, `Transfer.operation`, `Transfer.process context`. Preserve the exact dataset process context in the immutable transfer identity. Depends on T099.

- [X] T101 [US4] Implement bounded chunk streaming, established-library checksum verification, replay detection, accepted-range listing, and complete-file verification in `crates/server/src/services/chunks.rs`; stage bytes before opening publication transactions. Depends on T100.

- [X] T102 [US4] Implement finalization for dataset registration and AFS upload/replacement in `crates/server/src/services/transfer_publication.rs`; use coordinated native metadata/storage publication, expose published resource identities only after completion, and recover incomplete decisions before cleanup. Dataset registration reuses T089 guided validation and publishes its control-only submission provenance atomically; staging does not publish a binding. Depends on T101.

- [X] T103 [US4] Implement expiry, pre-decision cancellation, resumable status and fenced staging cleanup in `crates/server/src/services/transfer_cleanup.rs`; report cancellation after the commit decision truthfully and never delete committed content. Depends on T102.

- [X] T104 [US4] Implement every entity-file and snapshot operation in `crates/server/src/http/entity_files.rs` and `crates/server/src/http/snapshots.rs`, including paged entries and version-pinned range downloads; preserve revision, authorization, and availability semantics. Depends on T103.

- [X] T105 [US4] Implement all six transfer operations in `crates/server/src/http/transfers.rs` with streaming body limits, manifest revision checks, typed operation results, and bounded backpressure. Depends on T104.

- [X] T106 [US4] Implement record search/list routes, saved in-view filters, paging/readiness and contextual relationship navigation in `crates/ui/src/pages/records.rs`; distinguish similar authorized matches without leaking hidden counts. Depends on T105.

- [X] T107 [US4] Implement dataset and mutable-file panels, history, trash actions, and snapshot views in `crates/ui/src/components/files.rs` and `crates/ui/src/components/snapshots.rs`; distinguish immutable registrations from mutable content. Depends on T106.

- [X] T108 [US4] Implement bounded browser file slicing, ranged download, progress/resume/cancel and operation outcome views in `crates/ui/src/transfers/browser.rs` and `crates/ui/src/pages/transfers.rs`; let the browser supply Content-Length and never buffer a complete file in WASM. Depends on T107.

- [X] T109 [US4] Implement and run the files scenario and extend roundtrip coverage in `tools/xtask/src/scenarios/files.rs`; compare native available bytes/history/snapshots across handover, include 10 GiB interrupted transfers and concurrent interaction, and record memory/results in `artifacts/acceptance/us4.json`. Depends on T108.

**Checkpoint**: Complete T091–T109 and record the actual relevant checks before advancing. A story-level pass is scoped to its implemented capabilities; full compatibility is certified only in T150.

---

## Phase 7: User Story 5 — Safe collaboration and provenance (P2)

**Goal**: Expose safe reconciliation, native history, lifecycle actions, and recoverable editing across concurrent sessions.

**Independent test**: Two sessions edit the same record; the stale save cannot overwrite the first. Retry after an ambiguous failure without duplicating history, revoke access during editing, and perform permitted delete/restore followed by native history comparison.

Behavioral test tasks precede implementation; write the specified cases before adding the behavior they exercise. Contract refinement, where present, precedes those test definitions.

- [X] T110 [P] [US5] Add stale edits, same-key replay after lost responses, lock-time permission revocation, and delete/restore relationship cases in `tests/compatibility/collaboration.rs`; compare native attribution and ensure failures never appear as successful history.

- [X] T111 [P] [US5] Add two-session reconciliation, retained input, history visibility, deletion/restoration, and revoked-session scenarios in `tests/ui/collaboration.rs`.

- [X] T112 [US5] Complete conflict handling across native mutations and lifecycle routes in `crates/compatibility/src/openbis_7_0/mutations.rs` and `crates/server/src/http/entities.rs`; validate full canonical revisions under lock and apply consistent 428/412/409 behavior and replay ordering.

- [X] T113 [US5] Implement authorized native history display and lifecycle consequences in `crates/ui/src/components/history.rs` and `crates/ui/src/components/lifecycle.rs`; retain existing entries and show actual asynchronous outcomes. Depends on T112.

- [X] T114 [US5] Implement explicit reload/reconciliation with retained authorized inputs in `crates/ui/src/forms/reconcile.rs`; never auto-overwrite a newer revision or reveal newly restricted data after revocation. Depends on T113.

- [X] T115 [US5] Implement recovery and stale-coordinator-and-writer-fencing CLI scenarios in `tools/xtask/src/scenarios/recovery.rs`; run all configured crash points, live-old-owner fences, response pruning, replica replay and failed ownership transfer through public mutation paths. Depends on T114.

- [X] T116 [US5] Run collaboration/history/recovery cases and record committed-state, attributed history, denied actions, and truthful UI outcomes in `artifacts/acceptance/us5.json`; include handback validation for delete/restore and subsequent legacy edits. Depends on T115.

**Checkpoint**: Complete T110–T116 and record the actual relevant checks before advancing. A story-level pass is scoped to its implemented capabilities; full compatibility is certified only in T150.

---

## Phase 8: User Story 6 — Linux desktop client (P2)

**Goal**: Package the shared UI as an installable Linux application with narrowly scoped native integrations.

**Independent test**: Install .deb/AppImage packages on the declared Ubuntu/Debian and X11/Wayland matrix, run all core browser scenarios without opening a browser, and verify login expiry/version errors plus large-file selection, progress, interruption, resume, and cancellation.

Behavioral test tasks precede implementation; write the specified cases before adding the behavior they exercise. Contract refinement, where present, precedes those test definitions.

- [X] T117 [P] [US6] Add native bridge path/capability restrictions, credential storage, server-profile/version, and bounded transfer tests in `crates/desktop/tests/bridge.rs`; disallow arbitrary shell and filesystem access beyond approved selections.

- [X] T118 [P] [US6] Add desktop scenario adapters and parity assertions in `tests/ui/desktop.rs`, including catalog/process/review, access administration when available, keyboard/zoom, expired sessions, and incompatible servers.

- [X] T119 [US6] Implement the Tauri shell and least-privilege command permissions in `crates/desktop/src/main.rs`, `crates/desktop/tauri.conf.json`, and `crates/desktop/capabilities/main.json`; bundle the same Leptos assets and semantic routes with server profile selection. Use packaged asset discovery and documented platform directory APIs with overrides for preferences/cache; add Q04 coverage to `tests/ui/desktop.rs` for execution without the checkout and from a read-only application directory.

- [X] T120 [US6] Implement server profiles, session negotiation, OS credential storage and logout/revocation in `crates/desktop/src/profiles.rs` and `crates/desktop/src/credentials.rs`; keep tokens outside web local storage and block unsupported sessions/contracts. Depends on T119. Keep selected endpoints and configuration scoped to each profile/instance; add Q05 isolation evidence in `tests/ui/desktop_bridge.rs` without global configuration lookup.

- [X] T121 [US6] Implement approved native file dialogs and Rust streaming transport in `crates/desktop/src/transfers.rs` and `crates/ui/src/transfers/desktop.rs`; expose bounded progress events, ranges/resume/cancel, and truthful server operation outcomes without full payload copies across the bridge. Depends on T120.

- [X] T122 [US6] Implement .deb/AppImage builds on the oldest supported baseline in `tools/xtask/src/desktop.rs` and `.github/workflows/desktop.yml`; package runtime metadata and detect/report missing WebKitGTK/GTK requirements. Depends on T121.

- [X] T123 [US6] Implement browser and packaged desktop test-ui commands in `tools/xtask/src/ui.rs` and `fixtures/manifests/client-environments.json`; pin browser/WebDriver/runtime versions and execute the same scenario definitions on the declared environments. Depends on T122.

- [X] T124 [US6] Document installation, connection, credential handling, transfer recovery and supported environments in `docs/desktop.md`; show supported application actions rather than exposing internal build details in normal UI flows. Depends on T123. Document profile/directory overrides and resource discovery, including execution outside the checkout and from an unrelated working directory.

- [X] T125 [US6] Run the packaged desktop/browser parity matrix, including all currently implemented G01–G14 paths, and record results in `artifacts/acceptance/us6.json`; retain any later US7 administration cases for the final full-suite run rather than marking them passed early. Depends on T124.

**Checkpoint**: Complete T117–T125 and record the actual relevant checks before advancing. A story-level pass is scoped to its implemented capabilities; full compatibility is certified only in T150.

---

## Phase 9: User Story 7 — Complete Python/Rust automation and administration (P2)

**Goal**: Expose every public operation through Rust async/blocking and Python sync/async clients, with cross-replica reliability and shared administration workflows.

**Independent test**: Run every operation through all four SDK surfaces against the same seeded service, covering success, validation, access denial, applicable conflicts/retries, exact values, pagination, streamed transfers, governance and administration. Move requests between replicas and remove one without losing acknowledged effects.

Behavioral test tasks precede implementation; write the specified cases before adding the behavior they exercise. Contract refinement, where present, precedes those test definitions.

- [X] T126 [P] [US7] Add operation-catalog-driven conformance and method/signature tests in `tests/contracts/rust_sdk.rs` and `tests/contracts/python/test_sdk.py`; include result pruning, unknown required variants, precise values, stale preconditions, timeouts, retry budgets and all declared negative responses. Include Q04/Q05 cases with independent explicit endpoint/options objects, installed packages outside the checkout and altered working directories.

- [X] T127 [P] [US7] Add identity/group/membership/grant authorization and native history cases in `tests/compatibility/access_administration.rs` and graphical access scenarios in `tests/ui/access.rs`; cover changes taking effect across active sessions without privilege escalation.

- [X] T128 [US7] Implement all operationId-named async methods, typed errors, version negotiation, connection pooling and same-key retry policy in `crates/sdk/src/lib.rs`, `crates/sdk/src/client.rs`, and `crates/sdk/src/operations.rs`, using the shared contract types and explicit operation-status handling. Inject endpoint/options/transport dependencies through constructors; do not silently read environment variables or share mutable global configuration.

- [X] T129 [US7] Implement the complete opt-in blocking surface in `crates/sdk/src/blocking.rs` and document async-runtime restrictions; preserve identical operation/error semantics and bounded owned streaming readers. Depends on T128.

- [X] T130 [US7] Implement/generate typed Python request/result/error models, omission sentinels, precision-safe values and py.typed in `python/openmis/src/openmis/models.py`, `python/openmis/src/openmis/errors.py`, and `python/openmis/src/openmis/py.typed`; validate round trips against the shared JSON contracts. Depends on T129.

- [X] T131 [US7] Implement all operationId-named sync/async methods, pooled HTTPX transport, authentication/capability negotiation and bounded retries in `python/openmis/src/openmis/client.py`, `python/openmis/src/openmis/async_client.py`, and `python/openmis/src/openmis/transport.py`. Depends on T130. Inject endpoint/options/transport dependencies through constructors; keep environment-based loaders opt-in and prevent settings leaking between clients.

- [X] T132 [US7] Implement typed filter builders, bounded paginated iteration, explicit wait/cancel helpers and ResultPruned handling in `crates/sdk/src/helpers.rs` and `python/openmis/src/openmis/helpers.py`; timeout must not cancel server work or allocate a fresh mutation key. Depends on T131.

- [X] T133 [US7] Implement all four SDK transfer/range/stream helpers in `crates/sdk/src/transfers.rs`, `crates/sdk/src/blocking/transfers.rs`, and `python/openmis/src/openmis/transfers.py`; cover multi-file and empty manifests, chunk resume/checksums, cancellation and published resource identities. Depends on T132.

- [X] T134 [US7] Implement native identity/group/membership/grant mutations in `crates/compatibility/src/openbis_7_0/access_mutations.rs` through the durable coordinator, reusing native effective-role rules and attribution without granting implicit administrator rights. Depends on T133.

- [X] T135 [US7] Implement all 17 identity/group/membership/role/grant operations in `crates/server/src/http/access.rs`; apply conditional/idempotent mutation behavior and canonical authorization to every operation. Depends on T134.

- [X] T136 [US7] Implement graphical access administration in `crates/ui/src/pages/access.rs` using the same public routes, with explicit scope, validation, progress and denied-action feedback in both clients. Depends on T135.

- [X] T137 [US7] Generate versioned SDK API references and executable sync/async examples in `docs/api/python.md`, `docs/api/rust.md`, `examples/python/workflows.py`, and `examples/rust/workflows.rs`; cover metadata/process/review, files, handover and administration without requiring database access. Depends on T136. Document explicit configuration, timeout/endpoint options and independent client instances, with no machine-specific paths in examples.

- [X] T138 [US7] Build and locally install the typed Python wheel and Rust SDK from their package manifests in `python/openmis/pyproject.toml` and `crates/sdk/Cargo.toml`; verify declared Python/platform support and record package/contract versions in `artifacts/acceptance/sdk-packages.json` without publishing externally. Depends on T137.

- [X] T139 [US7] Implement sdk-parity in `tools/xtask/src/scenarios/sdk_parity.rs`; enumerate all 96 operations and run successful and applicable negative cases through Rust async/blocking and Python sync/async, including G01–G14 and all service/auth/admin endpoints. Depends on T138.

- [X] T140 [US7] Implement real multi-replica operation/failover tests in `tests/recovery/replicas.rs` and deployment profiles in `dev/compose.yml`; distribute requests across four API instances, terminate API/worker owners, and verify cross-instance polling/replay and zero lost or duplicate acknowledged effects. Depends on T139.

- [X] T141 [US7] Run complete SDK conformance, native access-administration round trips, multi-replica recovery and browser/desktop access/governance parity; update `tests/contracts/operation-coverage.json` with measured case evidence and write `artifacts/acceptance/us7.json`. Depends on T140.

**Checkpoint**: Complete T126–T141 and record the actual relevant checks before advancing. A story-level pass is scoped to its implemented capabilities; full compatibility is certified only in T150.

---

## Phase 10: Polish and cross-cutting acceptance

**Goal**: Complete operational documentation and measured release gates across every implemented story; only evidence-backed capabilities enter the supported matrix.

- [X] T142 Implement baseline/scaled workload generation and measurements in `tests/load/workload.rs` and `tools/xtask/src/load.rs` with the exact quickstart.md record/session/mix/duration/replica-loss profiles; capture latency, errors, acknowledged effects, recovery, queues, pool/CPU/storage saturation and per-stream memory.

- [ ] T143 Run baseline/scaled and interrupted 10 GiB transfer workloads, tune only demonstrated bottlenecks within the planned architecture, and publish environment plus cold/warm results in `docs/performance.md` and `artifacts/acceptance/performance.json`; include coordinator/authorization costs and enforce SC-006/SC-013 and the 16 MiB per-stream payload target. Depends on T142.

- [ ] T144 Prepare seeded tasks and evaluation materials in `docs/usability/protocol.md`, conduct the specified representative researcher and steward evaluations, and record anonymized observed results in `artifacts/acceptance/usability.json`; enforce SC-004/SC-005/SC-010 and never replace participant evidence with synthetic claims. Scheduling missing participants leaves this gate incomplete.

- [ ] T145 Complete browser/desktop keyboard, labels, focus, 200% zoom and clear outcome-state review for every core route in `tests/ui/accessibility.rs`; fix observed defects and record SC-007/SC-011 results in `artifacts/acceptance/accessibility.json`. Depends on T144.

- [X] T146 Document certified-target scope, deployment, least-privilege credentials, native services, handover/fencing, prepared/file recovery, backups and restoration in `docs/operations.md` and `docs/compatibility.md`; include unsupported states, explicit recovery checks, and the single-family writer requirement. Add `docs/configuration.md` with every setting, override precedence, defaults/required values, sensitivity, path bases, resource ownership and stop/reconfigure/start rules; document permitted protocol/native-layout constants and Q01–Q08 portability limits.

- [X] T147 Document researcher workflows, metadata catalog use, process composition, proposal export/review and approved activation in `docs/user-guide.md` and `docs/metadata-governance.md`; preserve the normative data-model/metadata-model distinction and explain product-side catalog preparation separately.

- [X] T148 Implement evidence aggregation and requirement traceability in `tools/xtask/src/acceptance.rs` and `tests/acceptance/coverage.json`; require every FR/NFR/SC, C01–C17, G01–G14, Q01–Q08 and all operation/client cases, distinguish unrun/failed/passed, and refuse a complete report when any required fixture or human evaluation is missing.

- [ ] T149 Run every applicable quickstart command from a clean setup, all required format/lint/type/test checks, native full round trips and final browser/desktop/SDK matrices; fix failures and synchronize actual commands/status in `README.md`, `specs/001-openmis-foundation/quickstart.md`, and `specs/001-openmis-foundation/plan.md`. Depends on T143, T145, T146, T147, T148. Execute the complete Q01–Q08 matrix from `tests/configuration/relocation.rs`, `tests/architecture/dependencies.rs` and the registered tool/client suites; use identical built artifacts on two isolated deployments with distinct roots/endpoints, spaces/non-ASCII paths, unrelated working directories and read-only application directories. Keep native stored references unchanged and write redacted evidence to `artifacts/acceptance/configuration.json`.

- [ ] T150 Generate the final acceptance report in `artifacts/acceptance/report.json` and publish the verified `openbis-7.0.0-openmis-null-array-history-1` profile in `fixtures/manifests/supported.json` and `docs/compatibility.md` only after all required gates pass; retain the upstream release digest, required patch ID/manifest, effective server digest and exact runtime/schema/storage/adapter identities, known source provenance and documented limitations, and keep 7.1.0 deferred. Unpatched receipts do not qualify this build. A full source tree is not an independent release gate. Depends on T149.

**Checkpoint**: Complete T142–T150 and record the actual relevant checks before advancing. A story-level pass is scoped to its implemented capabilities; full compatibility is certified only in T150.

---

## Dependencies and execution order

### Phase and story graph

```mermaid
flowchart TD
  Setup[Setup] --> Foundation[Verified fixtures and shared foundations]
  Foundation --> US1[US1 native interoperability]
  US1 --> US2[US2 metadata and process governance]
  US1 --> US3[US3 guided forms]
  US2 --> US3
  US1 --> US4[US4 search and files]
  US3 --> US4
  US1 --> US5[US5 collaboration]
  US3 --> US5
  US2 --> US6[US6 packaged Linux client]
  US4 --> US6
  US5 --> US6
  US2 --> US7[US7 complete SDKs and administration]
  US4 --> US7
  US5 --> US7
  US6 --> US7
  US7 --> Final[Cross-client acceptance and certification]
```

The graph expresses shared implementation dependencies; execute the numbered phases in order by default. Every story test seeds its own data and must not rely on a preceding test run. A selected later story can be evaluated independently once its listed shared prerequisites exist.

- Setup T001–T008 precedes foundation T009–T032; foundation completion blocks all story phases.
- US1 supplies native semantics, read/write/lifecycle primitives and handover. US4 adds resumable publication and mutable-file workflows; US5 adds collaboration presentation and end-to-end hardening. Their full acceptance remains required for the product compatibility claim.
- US2 reuses US1 native metadata and coordinated writes. US3 consumes approved process/metadata definitions and must first resolve the identified guided-submission contract.
- US4 uses the native adapter and shared record screens. US5 uses the native revision/history primitives and form state; neither replaces the foundational recovery protocol.
- US6 packages completed shared workflows. US7 adds administrative screens and reruns the packaged desktop/browser suites for those additions; this is a later integration gate, not a circular prerequisite for building the desktop shell.
- US7 validates all existing service operations through every SDK surface. Its administration mutations use the same native authorization and coordinator, followed by full graphical parity.
- Final release gates require every preceding task plus actual usability/performance and Q01–Q08 architecture/configuration evidence. No successful stub, skipped missing fixture, or endpoint-count-only check can certify a capability.

### Parallel examples by story

Each row is a disjoint test-authoring block; complete all earlier phase work before launching it. Register any shared test harness changes sequentially before the block.

| Story | Tasks that may run together | Separate work |
| --- | --- | --- |
| US1 | T033, T034, T035 | Native reads, handover fencing, record round trips |
| US2 | T055, T056, T057 | BAM preparation, service governance, steward UI scenarios |
| US3 | T081, T082 | Form value mapping and browser behavior; after T080 |
| US4 | T091, T092, T093, T094 | Search, transfer contracts, native storage/recovery, UI files |
| US5 | T110, T111 | Native concurrent-state behavior and two-session UI |
| US6 | T117, T118 | Native bridge and desktop scenario adapter |
| US7 | T126, T127 | SDK conformance and native/graphical access administration |

Setup also permits T003, T004 together; foundation permits T018, T019 together. Later implementation tasks modify shared entry points, migrations or routes and are sequential unless the checklist is explicitly refined to isolate them.

## Public operation ownership

All 96 current operationIds have a server implementation owner below. T015 maintains executable coverage; T128, T129, T131, T139 must expose and test every row through all four SDK surfaces. Other story tasks add validation, UI, and recovery around these routes.

| Domain | Server task | Operation IDs |
| --- | --- | --- |
| Service | T017 | `get_health`, `get_capabilities` |
| Authentication | T022 | `list_auth_providers`, `create_session`, `complete_session`, `get_session`, `delete_session`, `refresh_session` |
| Operations | T030 | `list_operations`, `get_operation`, `cancel_operation` |
| Entities | T049 | `list_entities`, `create_entity`, `get_entity`, `update_entity`, `delete_entity`, `restore_entity`, `change_entity_lifecycle` |
| Relations/history | T049 | `list_relations`, `create_relation`, `delete_relation`, `list_history` |
| Native definitions | T050 | `list_entity_types`, `get_entity_type`, `list_property_definitions`, `get_property_definition`, `list_vocabularies`, `get_vocabulary`, `list_vocabulary_terms` |
| Compatibility/handover | T051 | `get_compatibility`, `create_compatibility_assessment`, `create_handover`, `get_handover`, `update_handover` |
| Existing dataset reads | T052 | `list_dataset_files`, `download_dataset_file` |
| Metadata models/catalog | T071 | `list_models`, `get_model`, `export_model_bundle`, `preview_model`, `get_model_preview`, `apply_model_preview`, `list_model_applications`, `list_schema_catalog`, `get_schema_release` |
| Processes | T072 | `list_processes`, `create_process`, `get_process`, `update_process`, `get_process_revision`, `publish_process` |
| Metadata proposals | T073 | `list_schema_proposals`, `create_schema_proposal`, `get_schema_proposal`, `update_schema_proposal`, `export_schema_review_package`, `check_schema_proposal_review` |
| Search | T097 | `search_entities` |
| Mutable files/snapshots | T104 | `list_entity_files`, `create_directory`, `get_entity_file`, `update_entity_file`, `trash_entity_file`, `download_entity_file`, `move_entity_file`, `copy_entity_file`, `restore_entity_file`, `purge_entity_file`, `list_snapshots`, `create_snapshot`, `get_snapshot`, `delete_snapshot`, `list_snapshot_entries` |
| Transfers | T105 | `create_transfer`, `get_transfer`, `cancel_transfer`, `list_transfer_chunks`, `put_transfer_chunk`, `finalize_transfer` |
| Access administration | T135 | `list_identities`, `create_identity`, `get_identity`, `update_identity`, `delete_identity`, `list_groups`, `create_group`, `get_group`, `update_group`, `delete_group`, `list_memberships`, `create_membership`, `delete_membership`, `list_roles`, `list_grants`, `create_grant`, `delete_grant` |

## Requirement and acceptance traceability

These mappings identify implementation and evidence owners; they do not mark any requirement as passed. Each task also inherits applicable shared authorization, durability and field constraints.

| Requirement | Implementation / validation tasks |
| --- | --- |
| FR-001 | T009, T011, T047, T150 |
| FR-002 | T041, T042, T045, T046, T054 |
| FR-003 | T054, T070, T079, T109, T116 |
| FR-004 | T040, T047, T051 |
| FR-005 | T025, T048, T034 |
| FR-006 | T020, T021, T022, T033, T127 |
| FR-007 | T046, T052, T109 |
| FR-008 | T058, T063, T078 |
| FR-009 | T059, T060, T061, T079 |
| FR-010 | T069, T056 |
| FR-011 | T070, T056 |
| FR-012 | T067, T070, T056 |
| FR-013 | T066, T067, T070, T073 |
| FR-014 | T036, T037, T038, T049, T090 |
| FR-015 | T083, T084, T089 |
| FR-016 | T085, T082, T114 |
| FR-017 | T043, T088 |
| FR-018 | T095, T096, T097, T106 |
| FR-019 | T087, T106, T107, T113 |
| FR-020 | T101, T102, T105, T108, T109 |
| FR-021 | T031, T082, T145 |
| FR-022 | T031, T085, T086, T107, T145 |
| FR-023 | T042, T112, T114, T110 |
| FR-024 | T045, T113, T116 |
| FR-025 | T044, T110, T116 |
| FR-026 | T146, T147, T124, T137, T149 |
| FR-027 | T031, T087, T119, T125, T141 |
| FR-028 | T015, T128, T129, T131, T139 |
| FR-029 | T014, T130, T132, T133, T137 |
| FR-030 | T023, T027, T029, T140, T143 |
| FR-031 | T029, T030, T101, T103, T143 |
| FR-032 | T098, T099, T104, T109 |
| FR-033 | T134, T135, T136, T141 |
| FR-034 | T064, T065, T072, T075, T089 |
| FR-035 | T066, T068, T073, T076 |
| FR-036 | T067, T070, T056, T139 |
| FR-037 | T071, T072, T073, T125, T139, T141 |
| NFR-001 | T013, T015, T017, T031, T148, T149 |
| NFR-002 | T013, T017, T120, T128, T131, T146 |
| NFR-003 | T011, T017, T031, T058, T119, T124, T126, T149 |
| NFR-004 | T013, T015, T017, T032, T146, T148, T149 |

| Outcome | Evidence tasks |
| --- | --- |
| SC-001 | T054, T079, T109, T116, T150 |
| SC-002 | T033, T021, T127, T141 |
| SC-003 | T058, T061, T062, T078, T079 |
| SC-004 | T082, T144 |
| SC-005 | T106, T144 |
| SC-006 | T142, T143 |
| SC-007 | T145 |
| SC-008 | T032, T034, T092, T116, T140 |
| SC-009 | T052, T093, T109 |
| SC-010 | T075, T076, T144 |
| SC-011 | T125, T141, T145, T149 |
| SC-012 | T015, T139, T141 |
| SC-013 | T140, T142, T143 |
| SC-014 | T093, T109 |
| SC-015 | T056, T079, T125, T139, T141 |
| SC-016 | T064, T065, T080, T089, T079, T139 |
| SC-017 | T013, T017, T032, T119, T126, T149 |
| SC-018 | T013, T015, T032, T148, T149, T150 |

| Contract cases | Primary executable evidence |
| --- | --- |
| C01/C04/C16 | T033, T047, T054, T127 |
| C02/C03 | T035, T054, T079, T109, T116 |
| C05 | T093, T109 |
| C06–C13 | T019, T032, T093, T115, T140 |
| C14/C15 | T034, T048, T054 |
| C17 and G01–G14 | T056, T079, T125, T139, T141 |
| Q01/Q02/Q06 | T013, T017, T032, T149 |
| Q03 | T011, T013, T017, T149 |
| Q04/Q05 | T031, T119, T120, T126, T128, T131, T149 |
| Q07/Q08 | T013, T015, T032, T058, T148, T149 |
| Complete release gate | T148, T149, T150 |

## Implementation strategy

1. Complete setup and foundation (T001–T032), obtaining verified upstream evidence before claiming any native compatibility.
2. Build the first MVP increment: US1 (T033–T054). Demonstrate native record interoperability, read preservation and safe handover against the isolated 7.0.0 fixture. This is a technical interoperability MVP, not the complete OpenMIS product or full file/model certification.
3. Add US2 and US3 for the first steward/researcher browser workflow: supplied metadata, reviewed extensions, published processes and guided entry. Validate each story against fresh seeded fixtures.
4. Add US4 and US5 for complete search/file and collaboration workflows, including native file lifecycle, recovery, history and reconciliation evidence.
5. Package US6 and complete US7. Run all browser/desktop scenarios and every operation through each SDK surface after administration is added.
6. Complete performance, usability, documentation and clean-environment checks. Publish only supported capabilities backed by the final report. Keep incomplete tasks unchecked and document the specific missing evidence.

## Generation validation

| Phase/story | Task count |
| --- | ---: |
| Setup | 8 |
| Foundation | 24 |
| US1 | 22 |
| US2 | 25 |
| US3 | 11 |
| US4 | 19 |
| US5 | 7 |
| US6 | 9 |
| US7 | 16 |
| Polish | 9 |
| **Total** | **150** |

- 150 sequential unique IDs; all tasks start unchecked and include concrete file paths; all story-phase tasks carry the matching story label.
- 22 tasks are marked `[P]` in explicit disjoint blocks; parallel examples are provided for all seven stories.
- All 180 current table fields across 33 logical entities/records have direct canonical citations in implementing tasks. Prose state-machine and cross-field rules remain mandatory through the linked definitions and contracts.
- All 37 functional requirements, 4 engineering requirements, 18 outcomes, 96 operation IDs, C01–C17, G01–G14 and Q01–Q08 have mapped owners. This is planning coverage, not execution evidence.
- Extension configuration `.specify/extensions.yml` was absent at generation; no before/after task hooks were registered.
