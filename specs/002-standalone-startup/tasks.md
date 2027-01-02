---
description: "Dependency-ordered tasks for standalone OpenMIS startup"
---

# Tasks: Standalone OpenMIS startup

**Input** — [Specification](spec.md), [plan](plan.md), [research](research.md),
[data model](data-model.md), [startup contract](contracts/startup.md) and
[acceptance guide](quickstart.md).

**Prerequisites** — Follow the [constitution](../../.specify/memory/constitution.md)
and [configuration rules](../001-openmis-foundation/contracts/configuration.md).
The operator supplies PostgreSQL 18, an existing maintenance database and
the [role permissions](contracts/startup.md#recovery-decisions). The ordinary
server creates its reservation and application databases. No task depends on a foundation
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

- [X] T001 Register a dedicated `standalone` integration target in `crates/server/Cargo.toml`, scaffold the support and scenario modules referenced by `tests/standalone/main.rs`, and add `make test-standalone` in `Makefile` using the locked server build and an explicit disposable cluster input. Keep it separate from unit tests and native fixture discovery.
- [X] T002 [P] Build the PostgreSQL harness in `tests/standalone/support/postgres.rs` with an explicit disposable cluster, isolated target names and least-privilege roles. Leave both stores absent. Independently snapshot the maintenance reservation, catalogs and grants. Simulate loss only on test-owned targets and confine cleanup to this fixture.
- [X] T003 [P] Build the installed-process harness in `tests/standalone/support/process.rs` to copy the binary to a read-only location, supply an allowlisted environment and independent roots, supervise server and worker processes with timeouts, probe health, and capture diagnostics for redaction assertions.

**Checkpoint** — The new target builds without a native manifest, and an
unspecified test cluster produces a clear failure before any database changes.

## Phase 2: Foundational prerequisites

**Purpose** — Establish the mode boundary and shared identity checks before
allowing any database creation. Covers FR-001 and the selection rules in FR-005.

- [X] T004 [P] Register `tests/configuration/standalone.rs` in `tests/configuration/main.rs` and test old and explicit modes, file/environment/CLI precedence, invalid overrides, mixed targets, maintenance URL mismatch, identifier limits, pinned IDs, incomplete administrator settings, role-specific secrets, root resolution and redacted offline inspection.
- [X] T005 [P] Add refusal tests in `tests/standalone/selection.rs` for offline `config check`, missing legacy inputs, unreachable targets, unmarked or mismatched stores, unsafe roots, conflicting local and configured IDs and workers before creation. Assert unchanged catalogs, maintenance schema and files, no listener and no leaked credentials on rejection.
- [X] T006 Implement typed configuration for [`Startup.mode`](data-model.md), [`Startup.research_database`](data-model.md), [`Startup.control_database`](data-model.md), [`Startup.maintenance_database`](data-model.md), [`Startup.bootstrap_url_env`](data-model.md), [`Startup.expected_installation_id`](data-model.md) and [`Startup.administrator`](data-model.md) in `crates/server/src/config.rs` and `crates/server/src/config/standalone.rs`. Implement [input precedence](contracts/startup.md#selection-and-inputs) and role-aware secret resolution at the boundary in `crates/server/src/main.rs`. Defer setup secrets until a setup path is established.
- [X] T007 Define read-only inspection and comparison of [`StoreIdentity.installation_id`](data-model.md), [`StoreIdentity.kind`](data-model.md), [`StoreIdentity.version`](data-model.md), [`StoreIdentity.peer`](data-model.md) and [`StoreIdentity.state`](data-model.md) in `crates/coordination/src/bootstrap/identity.rs`. Export typed outcomes for absent, initializing, ready and rejected targets via `crates/coordination/src/bootstrap/mod.rs` and `crates/coordination/src/lib.rs`. Preserve the original database error category.
- [X] T008 Dispatch by validated mode in `crates/server/src/runtime.rs` before native setup. Preserve legacy checks. In `crates/server/src/config/paths.rs` and `crates/server/src/main.rs` validate roots, local bindings and pinned IDs before directory, log or database creation. Reject conflicts before mutation and run the configuration and selection tests.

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

- [X] T009 [P] [US1] In `tests/standalone/first_launch.rs`, launch without a checkout, Java, native environment, provider or application databases. Assert the prior name reservation, matching store identities, verified grants and migrations, closed initial admission, empty catalog, health and anonymous denial. Reject foreign reservation schemas, overlapping names, wrong clusters and insufficient privileges before creation.
- [X] T010 [P] [US1] In `tests/standalone/restart.rs`, compare IDs, migrations, grants and data after runtime-only restart and pinned attachment from a clean host. Verify restricted API and worker access and closed setup connections. Remove either or both test stores and retry from an empty root with setup credentials, both with and without a pin. Assert refusal with zero replacement DDL or new registration.

### Implementation for User Story 1

- [X] T011 [P] [US1] Implement [preflight and guarded creation](contracts/startup.md#first-launch-and-reuse) in `crates/coordination/src/bootstrap/provision.rs` and `crates/coordination/src/bootstrap/reservation.rs`. Verify cluster, roles, both targets and prior bindings before mutation. Under ordered locks reserve [`BootstrapReservation.targets`](data-model.md) and conditionally advance [`BootstrapReservation.phase`](data-model.md) in the private maintenance schema. Reject lost, unmarked, mismatched and partial installations. Quote names and create only under committed intent outside a transaction.
- [X] T012 [P] [US1] Embed an OpenMIS-owned research baseline in `crates/compatibility/src/standalone/migrations/0001_research.sql` and `crates/compatibility/src/standalone/mod.rs`, exported from `crates/compatibility/src/lib.rs`. Include store identity, migration checks, empty space, enrollment and access tables, and restricted grants. Check ownership before DDL and keep native SQL and fixture seeding out of this path.
- [X] T013 [US1] In `crates/coordination/src/bootstrap/mod.rs` reserve first, create and bind control via `control::initialize`, then create and migrate research. Reuse grant checks in `crates/coordination/src/control.rs`. In `crates/coordination/src/installation.rs` register the [initial owner, epoch, inventory and closed admission](contracts/startup.md#writer-admission). Verify restricted access, seal the reservation and publish research ready before control.
- [X] T014 [US1] Assemble `serve` and attach-only `worker` in `crates/server/src/runtime/standalone.rs` and `crates/server/src/runtime.rs`. Enforce binding and restore refusals before setup. Reject enrollment or writes before creation until those features are available. Only the server saves the verified binding atomically. Close setup connections before listening. In `crates/server/src/http/mod.rs` keep protected routes closed and suppress unavailable capabilities.
- [X] T015 [US1] Supply minimal secret-free `dev/openmis.standalone.toml` and document grants, ID retention, setup credential removal and replacement hosts in `docs/server-configuration.md`. Run the selection, first-launch and restart cases under two independent roots using `tests/standalone/main.rs`. Complete only the [US1 acceptance checks](quickstart.md#us1-launch-and-restart).

**Checkpoint** — A fresh PostgreSQL service can host OpenMIS after one launch.
Restart preserves existing data and needs no creation or migration privileges.

## Phase 4: User Story 2 — Protect existing data and recover first launch (P1)

**Goal** — Multiple starters, a failed launch or a wrong target cannot silently
replace a database or expose an incomplete service. Covers FR-004–FR-005 and SC-002.

**Independent test** — Use fresh isolated pairs for races and each interruption.
Use separate pre-populated sentinel stores for refusal cases. Compare identity,
schema, grants, records, files, process exit and listener state before and after.

### Tests for User Story 2

- [X] T016 [P] [US2] Use deterministic barriers in `tests/standalone/support/barriers.rs` to exercise concurrent servers, reversed and overlapping pairs, lock loss, duplicate creation and interruption at every [reservation and publication transition](contracts/startup.md#recovery-decisions) in `tests/standalone/recovery.rs`. For each resumable state retry with missing credentials first, then the documented minimum, including recovery without creation privileges.
- [X] T017 [P] [US2] Cover permission, authentication, TLS, timeout and offline failures, cross-cluster targets, unmarked and foreign databases, changed owners, drifted checksums, newer versions, missing reservations, lost or swapped stores, unsafe roots and legacy outages in `tests/standalone/isolation.rs`. Assert no changes to sentinels, fallback, premature readiness or sensitive diagnostics.

### Implementation for User Story 2

- [X] T018 [US2] Implement the [recovery decisions](contracts/startup.md#recovery-decisions) in `crates/coordination/src/bootstrap/recovery.rs` and `crates/coordination/src/bootstrap/provision.rs`. Reinspect after contention or duplicate creation, bound lock waits, stop on session loss and advance only proven phases under both locks. Resume partial publication without replaying completed migrations or grants.
- [X] T019 [US2] Integrate the recovery classifier in `crates/coordination/src/bootstrap/mod.rs` and `crates/server/src/runtime/standalone.rs` behind the US1 safety checks. Resolve the minimum phase-specific credentials in `crates/server/src/config/standalone.rs`, reject missing authority before mutation and preserve all refusal paths when new recovery cases are enabled.
- [X] T020 [US2] Map startup failures to stable, redacted phase diagnostics, operator actions and nonzero exits in `crates/server/src/main.rs` and `crates/server/src/runtime.rs`. Ensure failure releases resources and never opens admission. Preserve legacy configuration, fencing and outage behavior.
- [X] T021 [US2] Run `tests/standalone/recovery.rs` and `tests/standalone/isolation.rs` across both root layouts, including spaces, non-ASCII names and unrelated working directories. Complete the [US2 acceptance checks](quickstart.md#us2-recovery-and-isolation). Document verified retry, inspection and restore procedures in `docs/operations.md` and check them against the captured failure categories.

**Checkpoint** — A proven partial installation can resume. Every ambiguous
case fails safely and leaves the operator enough information to act.

## Phase 5: User Story 3 — Use the empty installation (P2)

**Goal** — Prove that a new installation supports an authenticated, durable
first workspace through the existing API. This follow-up covers FR-006–FR-007
and SC-003. The startup MVP runs without an identity provider.

**Independent test** — Exercise initial and offline enrollment on separate
pairs. Sign in, list zero spaces, create one, poll its receipt, restart both
processes and replay the same key. Verify one attributed record by ID and
deny the same access to a different subject. Repeat with failed activation
and controlled interruptions before and after the durable commit decision.

### Tests for User Story 3

- [X] T022 [P] [US3] Use the provider flow from `tests/contracts/oidc_fixture.rs` in `tests/standalone/auth.rs` to test both [enrollment paths](contracts/startup.md#first-administrator), unverified or unrelated first login, wrong ID or role, live services, concurrent attempts, rollback, changed mapping, revocation and attempted reenrollment. Assert one initial grant, no public setup route and no automatic promotion.
- [X] T023 [P] [US3] In `tests/standalone/workspace.rs` test capability filtering, disabled writes, access denial, creation, polling, restart and duplicate or conflicting keys via the [public API](../001-openmis-foundation/contracts/openapi.json). Implement every [writer failure test](contracts/startup.md#writer-failure-tests) in `tests/standalone/writer_failures.rs` with isolated process and database fencing in `tests/standalone/support/fencing.rs`. Exercise capacity, inventory, stale epochs, lease loss and crashes before and after the commit decision. Inspect receipts, claims, prepared transactions and effects independently.

### Implementation for User Story 3

- [X] T024 [US3] Implement [`Startup.administrator`](data-model.md) enrollment once in `crates/compatibility/src/standalone/access.rs` for creation and the [offline command](contracts/startup.md#first-administrator). Wire the separate role in `crates/server/src/main.rs` and `crates/server/src/config.rs`, lifetime service locks and exclusive enrollment in `crates/server/src/runtime/standalone.rs`, and initial enrollment in `crates/coordination/src/bootstrap/mod.rs`. Preserve the enrollment record across revocation and prevent ordinary startup from granting access.
- [X] T025 [US3] Isolate native project settings and username bindings in `crates/server/src/auth/settings.rs`. Select the identity directory in `crates/server/src/auth/sessions.rs`, `crates/server/src/http/auth.rs` and `crates/server/src/runtime/standalone.rs`. Use existing provider verification and authorization policies, recheck current grants and preserve session expiry, revocation and request protections.
- [X] T026 [US3] Implement empty listing, retrieval and attributed space creation with stable public IDs in `crates/compatibility/src/standalone/spaces.rs` and `crates/compatibility/src/standalone/mod.rs`. Reuse domain validation, check permissions, and make writes recoverable by durable operation identity.
- [X] T027 [US3] Implement [writer activation](contracts/startup.md#writer-admission) in `crates/coordination/src/installation.rs`, `crates/server/src/worker.rs` and `crates/server/src/runtime/standalone.rs`. Verify role, generation, inventory, grants, prepare budget and fencing before enabling the owner with admission closed. Open `crates/coordination/src/coordinator.rs` through its existing interface, then conditionally publish live admission. Guard dispatch and preparation, close on loss and reuse fenced resolution and publication for interrupted work.
- [X] T028 [US3] Connect standalone records and submission to `crates/server/src/services/records.rs`, `crates/server/src/http/entities.rs`, `crates/server/src/http/mutations.rs` and `crates/server/src/http/mod.rs`. Check live admission in capability reporting and `crates/coordination/src/jobs/queue.rs` before new work. Preserve [idempotent replay](../001-openmis-foundation/contracts/api-semantics.md#durable-mutations-and-retries) and require a durable operation link before HTTP 202.
- [X] T029 [US3] Run `tests/standalone/auth.rs`, `tests/standalone/workspace.rs` and `tests/standalone/writer_failures.rs` against fresh installations per the [US3 checks](quickstart.md#us3-enrollment-and-saves). Verify both enrollment paths, actor, operation ID and committed effect count through fenced recovery and replay. Document enrollment and operating limits in `docs/user-guide.md` and `docs/operations.md`.

**Checkpoint** — The administrator can save and reopen the first space. A
replay leaves exactly one record and no other user gains administrator access.

## Phase 6: Polish and cross-cutting concerns

- [X] T030 [P] Finalize `README.md`, `docs/configuration.md`, `docs/server-configuration.md`, `docs/operations.md` and `docs/architecture.md` with mode selection, grants and precedence, phase-specific secrets, offline enrollment, storage layout, backup and restoration of both stores and the reservation, ID retention, upgrades and capabilities. Check examples against `dev/openmis.standalone.toml`.
- [X] T031 [P] Run `make test-standalone` in `.github/workflows/checks.yml` with disposable PostgreSQL 18, a controlled identity provider and isolated worker fencing prerequisites, without native fixtures. Document equivalent setup, privileges and failure reporting in `docs/development.md`. Preserve source checks and native acceptance entry points.
- [X] T032 Follow `specs/002-standalone-startup/quickstart.md` from clean roots. Run `make check`, `make test-standalone` and native startup checks separately. In `specs/002-standalone-startup/implementation-status.md` link each acceptance criterion to actual evidence, record failed or unavailable checks and impact, and reassess the [constitution gates](plan.md#constitution-check). Keep SC-001–SC-003 independent of foundation release evidence.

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

US1 provides guarded initial creation and normal reuse. US2 and US3 both need US1
and use separate fresh installations. Run US2 first by default because it
protects stored data. US3 tests may start after US1. Serialize edits to
`crates/coordination/src/bootstrap/mod.rs`, `crates/server/src/runtime/standalone.rs`,
`crates/server/src/main.rs` and `docs/operations.md` across the two stories
and rerun both suites after integration.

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
