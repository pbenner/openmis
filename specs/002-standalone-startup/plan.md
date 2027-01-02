# Implementation Plan — Standalone OpenMIS startup

**Status** Planned on 2027-01-02. See the [specification](spec.md),
[startup contract](contracts/startup.md) and [logical fields](data-model.md).

## Technical context and decisions

Use the existing Rust 1.101 / edition 2024 workspace, Tokio, Axum, SQLx,
PostgreSQL 18 and locked Cargo dependencies. Use Rust integration tests for the
installed executable. Keep the [foundation boundaries](../001-openmis-foundation/plan.md)
and [constitution](../../.specify/memory/constitution.md). No embedded database
engine, bundled PostgreSQL daemon, new network service or alternate SDK API.

The current `crates/server/src/runtime.rs` opens a release manifest, expects an
already migrated control store, verifies a registered release, opens the native
pool and builds the native projector. Its worker uses idle dispatch. Existing
`register_installation` in `crates/coordination/src/installation.rs` assigns the
openBIS family. Neither default fits a new standalone installation. Branch on a
validated configuration variant before any of these legacy operations. Keep
the legacy branch intact, including its write restrictions.

## Constitution Check

Reviewed against [constitution v1.1.0](../../.specify/memory/constitution.md).
The original plan omitted this gate. This review reconstructs the criteria
for the initial design and evaluates the revised design before implementation.
It makes no retrospective claim of an earlier approval or passing runtime tests.

| Principle | Initial design requirement | Post-design assessment and required evidence |
| --- | --- | --- |
| I. Cohesive code | Keep policy independent of infrastructure and isolate legacy assumptions. | Aligned. Server injects typed settings, coordination owns persistence sequencing, adapters own SQL. T006–T014 and T032 cover boundaries and architecture checks. |
| II. Automated tests | Test acceptance, boundaries and failures before implementing each scenario. | Aligned after adding the replacement-host, recovery, offline enrollment and worker failure cases in T005, T009–T010, T016–T017 and T022–T023. T029 must demonstrate fencing and exactly one committed result. |
| III. Explicit interfaces | Define configuration, command outputs, compatible data and failure handling. | Aligned. The [startup contract](contracts/startup.md) defines role access, recovery, admission and diagnostics. T020, T024 and T032 check rejection, enrollment and unchanged legacy startup. |
| IV. Controlled complexity | Reuse existing authorization, coordination, contracts and dependencies. | Aligned. An independent reservation is necessary to distinguish a lost pair from a new site. No additional service, database engine or package is introduced. T011–T013 and T024–T028 preserve existing abstractions. |
| V. Reproducibility | Use locked builds, explicit disposable dependencies and current operating instructions. | Aligned. T001–T003, T015, T021 and T029–T032 provide reproducible local and CI checks, operator procedures and recorded results. |
| VI. Portable configuration | Resolve settings at the entry point, protect credentials and validate locations. | Aligned. T004–T008, T015 and T021 check precedence, redaction, ownership and relocation, including unrelated launch directories and replacement hosts. |

**Design decision** — Proceed without a constitutional exception. This change
adds no performance target and carries no certification evidence forward.
If implementation affects an established performance target, measure it under
its documented conditions. Before merge, review compatibility, maintainability,
test quality and documentation, run affected checks, and record actual results
and limitations in T032. Resolve failures or obtain a documented, time-limited
exception under Governance before merge.

## Ownership and layout

- `crates/server/src/config/` and `main.rs` resolve settings and secret sources.
  `runtime/standalone.rs` assembles dependencies before binding a listener.
  The local `standalone enroll-admin` command uses the same typed settings
  under a separate process role and never starts a listener.
  Keep CLI processing, filesystem policy and secrets out of the domain.
- `crates/coordination/src/bootstrap/` owns PostgreSQL database creation and
  cross-store startup sequencing. Reuse `control::initialize`, its migration
  verification and runtime role restrictions. Never run control migrations
  inside the research store. The existing control checks reject foreign schemas,
  so this plan provisions two logical databases on one PostgreSQL service.
  A private reservation in the existing maintenance database survives loss
  of either or both application databases. Normal runtime roles need no
  privilege on that schema. Persist the verified ID under the state root
  and document saving it separately for replacement hosts.
- `crates/compatibility/src/standalone/` owns a versioned OpenMIS research store,
  embedded SQL and access/space persistence. Keep its database rules separate
  from `openbis_7_0`. Use existing domain objects, permission rules, public
  identifiers and wire representations. Ship the empty baseline with the binary.
  Never derive it at startup from a dump, installer, live native catalog or fixture.
- `crates/server/src/auth/`, `services/` and `http/` select narrow store
  interfaces where code currently requires native readers. Preserve provider
  verification, authorization and the existing OpenAPI routes. The standalone
  worker executes supported commands under the coordinator using a dedicated
  writer role. Keep API readers unable to mutate research tables. Store
  the initial enrollment history, grant and writer role atomically in the
  research adapter. Share that transaction between creation and the optional
  [offline command](contracts/startup.md#first-administrator).
- `tests/standalone/` exercises real PostgreSQL and ordinary binaries.
  Register a separate Cargo target and Make entry point so this suite does not
  inherit the openBIS manifest requirement in `tests/conftest.py`. Preserve
  existing fixture gates. Supply the test cluster and any test identity provider
  explicitly, never discover a developer installation.

## Installation and writer lifecycle

Before creating either database, enforce the [preflight checks](contracts/startup.md#first-launch-and-reuse)
and reserve both names. Only initial or interrupted setup uses the maintenance
and control owner credentials. Offline enrollment also needs the research
owner credential. The [recovery table](contracts/startup.md#recovery-decisions)
governs each transition. Seal the reservation before publishing either ready
marker. Existing ready hosts verify their binding with runtime credentials.
An expected installation ID pins replacement hosts to attachment only.

T013 registers OpenMIS at epoch 1 with read-only mode and admission explicitly
closed. Supply the actual research schema version in `database_versions` for
the [coordinator inventory check](../../crates/coordination/src/coordinator.rs#L311).
The space workflow has one research participant and no registered file roots.
Only T027 introduces the [writer activation sequence](contracts/startup.md#writer-admission).
Keep permission to open a coordinator distinct from permission to accept new
jobs. Reuse the control installation row, existing queue, fenced recovery,
decision and publication paths. Check live worker registration in the API
and queue before new admission. Preserve durable receipts on replay.

## Delivery and validation

Deliver startup, safe refusal and normal restart in T001–T015. Then implement
recovery of proven incomplete setup and exercise races in T016–T021. Follow
with both enrollment paths, authenticated saves and the
[writer failure tests](contracts/startup.md#writer-failure-tests) in T022–T029.
Use isolated process and database fencing for the interrupted-writer cases.
Keep fencing and test cluster administration credentials in the disposable
harness and out of server and worker environments. Limit unsupported features
through capability negotiation, including native search, handover,
file services and native-only administration. Reuse public paths and DTOs from
[OpenAPI](../001-openmis-foundation/contracts/openapi.json) and the existing
[API semantics](../001-openmis-foundation/contracts/api-semantics.md).
This work adds no public database management operation.

Exercise at least two fresh configured roots, non-ASCII and space-containing
paths, read-only installed application files and separate launch directories.
Keep test evidence independent of certification for openBIS. Run the existing
architecture, formatting, lint, type and test checks plus the standalone suite.
Document configuration, privilege separation, upgrades and recovery with the
implementation. Do not mark broader release gates passed from these results.
