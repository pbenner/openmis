---
description: "Dependency-ordered tasks for standalone OpenMIS startup"
---

# Tasks: Standalone OpenMIS startup

**Input** — [Specification](spec.md), [plan](plan.md), [research](research.md),
[data model](data-model.md), [startup contract](contracts/startup.md) and
[acceptance guide](quickstart.md).

**Prerequisites** — Follow the [constitution](../../.specify/memory/constitution.md)
and [configuration rules](../001-openmis-foundation/contracts/configuration.md).
The operator supplies PostgreSQL 18 and roles. The ordinary server creates
the application databases. No task in this feature depends on a foundation
release gate, a native installer or an openBIS database for standalone use.

**Tests** — Write the specified tests first. Observe a failure for the missing
behavior, then implement it and rerun the tests. Keep passing regression cases.
Report missing external prerequisites explicitly. A skipped run provides no
acceptance evidence.

## Format and paths

IDs are local to feature 002. `[P]` tasks in the same group can run concurrently
after their shared prerequisites. `[US1]` through `[US3]` match the specification.
All code and test paths are repository-relative. Links to design documents
are relative to this file.

## Phase 1: Setup

**Purpose** — Exercise the installed executable with an isolated PostgreSQL
service and no native fixture configuration.

- [ ] T001 Register a dedicated `standalone` integration target in `crates/server/Cargo.toml`, scaffold the support and scenario modules referenced by `tests/standalone/main.rs`, and add `make test-standalone` in `Makefile` using the locked server build and an explicit disposable cluster input. Keep it separate from unit tests and native fixture discovery.
- [ ] T002 [P] Build the PostgreSQL harness in `tests/standalone/support/postgres.rs` to verify the disposable cluster, allocate isolated names and least-privilege roles per case, leave both target databases absent, snapshot catalogs and grants independently, and clean up only resources owned by that case.
- [ ] T003 [P] Build the installed-process harness in `tests/standalone/support/process.rs` to copy the binary to a read-only location, supply an allowlisted environment and independent roots, supervise server and worker processes with timeouts, probe health, and capture diagnostics for redaction assertions.

**Checkpoint** — The new target builds without a native manifest, and an
unspecified test cluster produces a clear failure before any database changes.

## Phase 2: Foundational prerequisites

**Purpose** — Establish the mode boundary and shared identity checks before
allowing any database creation. Covers FR-001 and the selection rules in FR-005.

- [ ] T004 [P] Register `tests/configuration/standalone.rs` in `tests/configuration/main.rs` and test old and explicit modes, file/environment/CLI precedence, malformed overrides, mixed targets, identifier limits, incomplete administrator settings, role-specific secret access, root resolution and redacted offline inspection.
- [ ] T005 [P] Add process and store inspection cases in `tests/standalone/selection.rs` for offline `config check`, missing legacy inputs, absent versus unreachable targets, unmarked and mismatched stores, and worker startup before creation. Assert unchanged catalogs and files, no listener and no leaked credentials on rejection.
- [ ] T006 Implement typed configuration variants for [`Startup.mode`](data-model.md), [`Startup.research_database`](data-model.md), [`Startup.control_database`](data-model.md), [`Startup.bootstrap_url_env`](data-model.md) and [`Startup.administrator`](data-model.md) in `crates/server/src/config.rs` and `crates/server/src/config/standalone.rs`. Resolve the remaining [contract inputs](contracts/startup.md#selection-and-inputs) at the process boundary in `crates/server/src/main.rs` with role-aware secret loading and explicit override mappings.
- [ ] T007 Define read-only inspection and comparison of [`StoreIdentity.installation_id`](data-model.md), [`StoreIdentity.kind`](data-model.md), [`StoreIdentity.version`](data-model.md), [`StoreIdentity.peer`](data-model.md) and [`StoreIdentity.state`](data-model.md) in `crates/coordination/src/bootstrap/identity.rs`. Export typed outcomes for absent, initializing, ready and rejected targets via `crates/coordination/src/bootstrap/mod.rs` and `crates/coordination/src/lib.rs`. Preserve the original database error category.
- [ ] T008 Dispatch by validated mode in `crates/server/src/runtime.rs` before manifest, native pool and projector setup. Keep legacy checks intact, gate standalone startup on verified stores, and separate non-mutating path checks from owned directory and log creation in `crates/server/src/config/paths.rs` and `crates/server/src/main.rs`. Run the configuration and selection tests.

**Checkpoint** — Existing configurations follow the original path. Inspection
works offline. No failed legacy startup can enter the provisioning path.

## Phase 3: User Story 1 — Start a new installation (P1, MVP)

**Goal** — One `serve` command creates a durable empty installation and starts
the API without any openBIS resources. Covers FR-001–FR-003 and SC-001.

**Independent test** — Start with roles only. Compare independent SQL snapshots
before launch, after health succeeds and after a restart without setup credentials.
Verify one installation, an empty catalog, stable schema histories and a worker
that attaches without provisioning.

### Tests for User Story 1

- [ ] T009 [P] [US1] In `tests/standalone/first_launch.rs`, launch the installed server without a checkout, Java, native environment, provider or pre-created targets. Assert the configured pair, role grants, migration histories, matching identities, empty research tables, health response and denial of anonymous protected requests.
- [ ] T010 [P] [US1] In `tests/standalone/restart.rs`, restart with restricted credentials alone, compare identities, migration counts and persisted rows, and attach a worker. Verify the API cannot write research tables, workers cannot create databases and no provisioning connection remains open.

### Implementation for User Story 1

- [ ] T011 [P] [US1] Implement the fresh and ready paths in `crates/coordination/src/bootstrap/provision.rs` per [first launch and reuse](contracts/startup.md#first-launch-and-reuse). Validate the cluster, roles and both targets, lock both names in stable order on one maintenance session, recheck absence, and expose guarded creation with quoted identifiers and a clean PostgreSQL template outside transactions. Reject ambiguous or incomplete states until recovery is implemented.
- [ ] T012 [P] [US1] Embed an OpenMIS-owned research baseline in `crates/compatibility/src/standalone/migrations/0001_research.sql` and `crates/compatibility/src/standalone/mod.rs`, exported from `crates/compatibility/src/lib.rs`. Include the store identity, migration checks, empty space and access tables, and restricted grants. Check ownership before DDL and keep native SQL and fixture seeding out of this path.
- [ ] T013 [US1] Sequence control creation, verified `control::initialize`, durable pair reservation, research creation and migration, restricted reconnection and ready publication in `crates/coordination/src/bootstrap/mod.rs`. Add standalone registration in `crates/coordination/src/installation.rs` and reuse identity and grant checks in `crates/coordination/src/control.rs`. Keep admission closed during setup and distinguish standalone provenance from a native release.
- [ ] T014 [US1] Assemble `serve` and attach-only `worker` in `crates/server/src/runtime/standalone.rs` and `crates/server/src/runtime.rs`. Initialize owned roots, verify and atomically persist the local binding, release setup connections and start the existing HTTP service only after verification. In `crates/server/src/http/mod.rs` keep protected routes closed without authentication and suppress unavailable capabilities.
- [ ] T015 [US1] Supply a minimal secret-free `dev/openmis.standalone.toml` and first-launch instructions in `docs/server-configuration.md`. Run the selection, first-launch and restart cases with that example under two independent roots using `tests/standalone/main.rs`. Compare the results with [acceptance steps 1–4](quickstart.md).

**Checkpoint** — A fresh PostgreSQL service can host OpenMIS after one launch.
Restart preserves existing data and needs no creation or migration privileges.

## Phase 4: User Story 2 — Protect existing data and recover first launch (P1)

**Goal** — Multiple starters, a failed launch or a wrong target cannot silently
replace a database or expose an incomplete service. Covers FR-004–FR-005 and SC-002.

**Independent test** — Use fresh isolated pairs for races and each interruption.
Use separate pre-populated sentinel stores for refusal cases. Compare identity,
schema, grants, records, files, process exit and listener state before and after.

### Tests for User Story 2

- [ ] T016 [P] [US2] Exercise concurrent servers on separate ports, reversed and overlapping target pairs, lock loss, duplicate creation and process interruption at each creation, marking, migration and publication boundary in `tests/standalone/recovery.rs`. Use deterministic test barriers in `tests/standalone/support/barriers.rs`. Assert one installation or explicit recovery instructions for unprovable ownership.
- [ ] T017 [P] [US2] Cover permission, authentication, TLS, timeout and offline failures, cross-cluster targets, empty unmarked and foreign databases, changed owners, drifted checksums, newer versions, lost or swapped stores, unsafe roots and native outages in `tests/standalone/isolation.rs`. Assert no mutations to sentinels, fallback, premature readiness or sensitive diagnostics.

### Implementation for User Story 2

- [ ] T018 [US2] Implement reconciliation in `crates/coordination/src/bootstrap/recovery.rs` and `crates/coordination/src/bootstrap/provision.rs`. Reinspect after contention or duplicate creation, bound lock waits, stop on session loss and advance only recorded, owned stages under both locks. Handle a crash between store publications without replaying completed migrations.
- [ ] T019 [US2] Enforce pair, ownership, privilege, schema and local binding checks before any setup or reuse in `crates/coordination/src/bootstrap/identity.rs`, `crates/coordination/src/bootstrap/mod.rs` and `crates/server/src/runtime/standalone.rs`. Require inspection for unmarked targets and restoration for missing ready stores, including loss of both with an existing local binding.
- [ ] T020 [US2] Map startup failures to stable, redacted phase diagnostics, operator actions and nonzero exits in `crates/server/src/main.rs` and `crates/server/src/runtime.rs`. Ensure failure releases resources and never opens admission. Preserve legacy configuration, fencing and outage behavior.
- [ ] T021 [US2] Run `tests/standalone/recovery.rs` and `tests/standalone/isolation.rs` across both root layouts, including spaces, non-ASCII names and unrelated working directories. Document verified retry, inspection and restore procedures in `docs/operations.md` and check them against the captured failure categories.

**Checkpoint** — A proven partial installation can resume. Every ambiguous
case fails safely and leaves the operator enough information to act.

## Phase 5: User Story 3 — Use the empty installation (P2)

**Goal** — Prove that a new installation supports an authenticated, durable
first workspace through the existing API. This follow-up covers FR-006–FR-007
and SC-003. The startup MVP runs without an identity provider.

**Independent test** — Start a new pair with a controlled provider, administrator
mapping and writes enabled. Sign in, list zero spaces, create one, poll its
receipt, restart both processes and replay the same key. Verify one attributed
record by ID and deny the same access to a different subject.

### Tests for User Story 3

- [ ] T022 [P] [US3] Use the provider flow from `tests/contracts/oidc_fixture.rs` in `tests/standalone/auth.rs` to exercise exact provider and subject matching, an unrelated first login, absent mapping, changed mapping on restart, session revocation and anonymous denial. Verify no default account or public setup operation exists.
- [ ] T023 [P] [US3] In `tests/standalone/workspace.rs`, drive the [public API](../001-openmis-foundation/contracts/openapi.json) through the installed server and worker. Assert capability filtering, empty list, space creation, operation polling, post-restart readback, duplicate and conflicting key behavior, denied access and independent SQL counts. Cover disabled writes and unsupported operations.

### Implementation for User Story 3

- [ ] T024 [US3] Persist the initial [`Startup.administrator`](data-model.md) binding and grant during verified initialization in `crates/compatibility/src/standalone/access.rs` and `crates/coordination/src/bootstrap/mod.rs`. Check the stored binding on reuse and prevent a restart from creating or restoring a grant.
- [ ] T025 [US3] Isolate native project settings and username bindings in `crates/server/src/auth/settings.rs`. Select the identity directory in `crates/server/src/auth/sessions.rs`, `crates/server/src/http/auth.rs` and `crates/server/src/runtime/standalone.rs`. Use existing provider verification and authorization policies, recheck current grants and preserve session expiry, revocation and request protections.
- [ ] T026 [US3] Implement empty listing, retrieval and attributed space creation with stable public IDs in `crates/compatibility/src/standalone/spaces.rs` and `crates/compatibility/src/standalone/mod.rs`. Reuse domain validation, check permissions, and make writes recoverable by durable operation identity.
- [ ] T027 [US3] Wire a space command handler into `crates/server/src/worker.rs` and `crates/server/src/runtime/standalone.rs` using `crates/coordination/src/coordinator.rs`. Verify the standalone participant inventory, prepared transaction capacity and writer generation before opening write admission. Recheck the epoch and authorization before dispatch. Preserve one outcome across lost leases, retries and restarts without invoking native handlers.
- [ ] T028 [US3] Connect standalone records and durable submission to `crates/server/src/services/records.rs`, `crates/server/src/http/entities.rs`, `crates/server/src/http/mutations.rs` and `crates/server/src/http/mod.rs`. Reuse the [session, operation and error contracts](../001-openmis-foundation/contracts/api-semantics.md), advertise only supported operations and reject unavailable features before queuing work.
- [ ] T029 [US3] Run the two-subject scenario in `tests/standalone/auth.rs` and `tests/standalone/workspace.rs` against a fresh installation. Verify the persisted ID, actor, receipt and effect count through restart and replay, then document the supported workflow and limits in `docs/user-guide.md`.

**Checkpoint** — The administrator can save and reopen the first space. A
replay leaves exactly one record and no other user gains administrator access.

## Phase 6: Polish and cross-cutting concerns

- [ ] T030 [P] Finalize `README.md`, `docs/configuration.md`, `docs/server-configuration.md`, `docs/operations.md` and `docs/architecture.md` with the two startup paths, minimum PostgreSQL grants, source precedence, first-launch and runtime secrets, storage layout, backup of both stores, supported upgrades, restore procedure and capability limits. Check every example against `dev/openmis.standalone.toml`.
- [ ] T031 [P] Add an isolated PostgreSQL 18 job to `.github/workflows/checks.yml` that runs `make test-standalone` without any native fixture. Document equivalent local setup and failure reporting in `docs/development.md`. Keep the existing source checks and native acceptance entry points intact.
- [ ] T032 Follow `specs/002-standalone-startup/quickstart.md` from clean roots. Run `make check`, `make test-standalone` and the existing native startup checks separately. Record commands, prerequisites, results and any unavailable checks in `specs/002-standalone-startup/implementation-status.md`. Verify SC-001–SC-003 independently of foundation release evidence.

## Dependencies and execution order

### Phase dependencies

```text
Setup T001 → (T002 + T003)
  → Foundation (T004 + T005) → T006 → T007 → T008
  → US1 (T009 + T010) → (T011 + T012) → T013 → T014 → T015
       ├─ US2 (T016 + T017) → T018 → T019 → T020 → T021
       └─ US3 (T022 + T023) → T024 → T025 → T026 → T027 → T028 → T029
  → Both stories complete → (T030 + T031) → T032
```

### User story dependencies

US1 provides initial creation and normal reuse. US2 and US3 both need US1
and use separate fresh installations. Run US2 first by default because it
protects stored data. US3 tests may start after US1. Serialize edits to
`crates/coordination/src/bootstrap/mod.rs` and `crates/server/src/runtime/standalone.rs`
across the two stories and rerun both suites after integration.

### Within each story

Complete each test group before the corresponding implementation. A plus
sign groups independent tasks. Each arrow requires completion of the preceding
group. Keep the tests executable as modules are added and update relevant
operating instructions in the same increment as the behavior they describe.

### Parallel opportunities

After T001 the database and process harnesses can proceed together. T004 and
T005 cover separate test surfaces. After both follow-up stories, T030 and
T031 can proceed together before the final clean run.

### Parallel example for User Story 1

Run T009 and T010 together with independent clusters or isolated names. After
both tests demonstrate the missing behavior, T011 can implement guarded
creation while T012 supplies the research schema. T013 joins those paths.

### Parallel example for User Story 2

Run T016 on disposable interrupted launches alongside T017 on separately
prepared sentinel targets. Never point either test at a shared deployment.

### Parallel example for User Story 3

Run T022 with separate provider subjects alongside T023 with its own server,
worker and database pair. Each test owns its provider state and ports.

## Implementation strategy

1. **MVP first.** Complete T001–T015 and demonstrate first launch and ordinary
   restart with no openBIS installation. Leave uncertain states closed.
2. **Safe deployment.** Complete T016–T021 before relying on recovery or
   concurrent provisioning. Recheck that legacy outages cannot trigger creation.
3. **First workspace.** Complete T022–T029 to exercise a durable application
   operation. Use fresh test data so no story relies on prior test execution.
4. **Validation.** Finish T030–T032. Keep the [foundation checklist](../001-openmis-foundation/tasks.md)
   and its release decisions separate.
