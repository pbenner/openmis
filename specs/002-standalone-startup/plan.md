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

## Ownership and layout

- `crates/server/src/config/` and `main.rs` resolve settings and secret sources.
  `runtime/standalone.rs` assembles dependencies before binding a listener.
  Keep CLI processing, filesystem policy and secrets out of the domain.
- `crates/coordination/src/bootstrap/` owns PostgreSQL database creation and
  cross-store startup sequencing. Reuse `control::initialize`, its migration
  verification and runtime role restrictions. Never run control migrations
  inside the research store. The existing control checks reject foreign schemas,
  so this plan provisions two logical databases on one PostgreSQL service.
- `crates/compatibility/src/standalone/` owns a versioned OpenMIS research store,
  embedded SQL and access/space persistence. Keep its database rules separate
  from `openbis_7_0`. Use existing domain objects, permission rules, public
  identifiers and wire representations. Ship the empty baseline with the binary.
  Never derive it at startup from a dump, installer, live native catalog or fixture.
- `crates/server/src/auth/`, `services/` and `http/` select narrow store
  interfaces where code currently requires native readers. Preserve provider
  verification, authorization and the existing OpenAPI routes. The standalone
  worker executes supported commands under the coordinator using a dedicated
  writer role. Keep API readers unable to mutate research tables.
- `tests/standalone/` exercises real PostgreSQL and ordinary binaries.
  Register a separate Cargo target and Make entry point so this suite does not
  inherit the openBIS manifest requirement in `tests/conftest.py`. Preserve
  existing fixture gates. Supply the test cluster and any test identity provider
  explicitly, never discover a developer installation.

## Delivery and validation

Deliver the startup path and normal restart first. Keep safety checks active
from the first commit. Then exercise failure recovery and legacy isolation,
followed by one authenticated durable workspace scenario. Limit unsupported
features through capability negotiation, including native search, handover,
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
