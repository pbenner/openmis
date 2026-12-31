# Implementation Plan: OpenMIS Foundation

**Branch**: 001-openmis-foundation (Spec Kit feature identifier; no Git branch exists)
| **Date**: 2026-12-27; engineering amendment 2026-12-28 | **Spec**: [spec.md](spec.md)

## Summary

Build a Rust service compatible with pinned openBIS 7.x installations, a shared Rust
browser/Linux desktop UI, and complete Python/Rust client libraries. Keep the existing
metadata databases and committed file layout authoritative and unchanged. Isolate
OpenMIS operational state in a separate control database. Controlled handover selects
the active application family; multiple OpenMIS instances can operate within that family.

The user-approved client extension is recorded in Stories 6–7. The corrected Story 2
and FR-034–FR-037 add supplied metadata models, process definitions, and source-maintainer review;
SC-015–SC-016 cover their governance and versioning gates. Phase 0 research and Phase 1 design are complete. This is a plan;
the initial workspace and dependency smoke builds now exist, while application workflows,
compatibility certification, and performance results remain incomplete. Current progress
and blockers are recorded in [implementation-status.md](implementation-status.md).

Constitution v1.1.0 and NFR-001–NFR-004 require explicit dependency boundaries,
centralized typed configuration, portable resource locations and corresponding evidence.
The upstream release informs native behavior; its architecture and deployment assumptions
are not inherited. [The configuration contract](contracts/configuration.md) is normative.

Terminology follows [the specification](spec.md#terminology): a **data model** combines
a research workflow with metadata at every node. A **metadata model** supplies reusable
definitions, including those distributed by bam-masterdata. A **process definition** stores
the workflow and its bindings to pinned metadata definitions. The data model is their
resolved composition; this feature provides guided research work without automated execution.

The required implementation baseline is
`openbis-7.0.0-openmis-null-array-history-1`: the downloaded
`openbis-release-7.0.0+1782999440.tar.gz`, its bundled sources/installer, and the pinned
local history-reader patch. The upstream input is pinned by SHA-256 in
[the reference manifest](../../references/openbis/sources.lock.json). Verify it using
`tools/fetch_openbis_releases.py`; inventory and safely extract the needed members while
retaining licenses. Confirmed sources include 3,377 Java API/shared ZIP entries (1,261
unique source paths) and Python and
JavaScript clients; see [the source inventory](../../references/openbis/api-sources.json).
Inspect the installer payload and prepare the isolated native reference installation
without waiting for a full Git checkout or Software Heritage archive. Those are optional
references for specific remaining source gaps; their tag identity is not proof of this
bundle's build commit. Complete server source coverage remains unverified; the patched
native fixture is running and its patch-specific checks passed. Full compatibility
remains unfinished. The sole initial target is patched 7.0.0; 7.1.0 remains deferred. See
[the setup notes](../../references/openbis/README.md) for validation steps.

The 2026-12-28 user-approved reference amendment requires the local null-array history
reader fix for programming and validating OpenMIS. Use the exact
[patch manifest](../../fixtures/manifests/openbis-7.0.0-null-array-history.json) and
the [patched candidate profile](../../fixtures/openbis-7.0.0/compatibility-profile.patched.json).
All new native adapter, metadata-model, file, client and handover acceptance work uses
this effective reference. Prepare new fixtures from the upstream input, apply and verify
the patch, then collect fresh observations. T054 integrates this selection into the public
scenario tooling; the existing target name alone does not prove that the patch is loaded.
Preserve original artifacts and historical observations. The patch fixes the native
history exception without relaxing acceptance obligations or changing the database.

## Technical Context

**Language/Version**: Rust 1.101.0 / edition 2024; Python >=3.11 for the public Python SDK
and BAM preparation. Python tooling uses uv and a local .venv.

**Primary Dependencies**: Tokio 1.55.0, Axum 0.8.9, SQLx 0.9.1, Leptos 0.8.23,
Tauri 2.13.1, reqwest 0.13.5, HTTPX 0.29.0; Serde and established authentication/TLS
libraries selected and locked with the first compiling workspace. Individual baselines
are researched; combined compatibility must be built and tested.

**Storage**: Existing openBIS 7.0.0 PostgreSQL databases and storage roots. The packaged
database migration library accepts PostgreSQL 18 and excludes 17 by default; the reference
runtime is pinned to PostgreSQL 18.7. See the [runtime evidence](../../fixtures/manifests/openbis-7.0.0-runtime.json).
Separate openmis_control database
for coordination, sessions, provenance and derived indexes. Verify exact database schema revision,
PostgreSQL patches and image digests from frozen fixtures before writes.

**Testing**: Rust unit/property/contract/integration tests; pytest and static checks for
Python; browser and Linux WebDriver workflows; differential upstream fixtures; crash and
recovery injection; reproducible load/streaming tests. Test commands are in quickstart.md.

**Target Platform**: Linux server x86-64; browser Chromium/Firefox stable versions pinned
in validation; Linux desktop x86-64 Ubuntu 22.04/24.04 and Debian 12, X11/Wayland.
Native mobile clients and offline editing are excluded.

**Project Type**: Rust workspace with server/worker, compatibility adapters, shared UI,
desktop shell and Rust SDK; a separately packaged Python SDK and model-preparation tool.

**Performance Goals**: Existing SC-006: 100k records / 50 sessions, p95 browse/save <=2s
and search <=3s. SC-013: 1M records / 500 sessions / 100 operations per second on four
instances, same latency targets, no lost acknowledged or duplicate recovered mutations.
Transfer memory target <=16 MiB payload buffering per active stream, tested with 10 GiB
files. These are acceptance targets, not benchmarks already achieved.

**Constraints**: No legacy database schema migrations or added indexes; no data conversion;
stable identifiers and semantic/history/access parity; one application family owns writes;
all public capabilities available through both SDKs; no success before durable commit.
No embedded machine-specific deployment roots or endpoints; packaged applications run
without the checkout, and configuration is validated before work is admitted.

**Scale/Scope**: Four API replicas, bounded workers and shared storage in the initial
scaling test. Reference environment: each API replica 4 vCPU/8 GiB; PostgreSQL 16 vCPU/
64 GiB/NVMe with storage latency recorded; two workers sharing 8 vCPU/16 GiB; 1 Gbit LAN.
Record exact environment and cold/warm runs. Results may not be generalized beyond it.

## Constitution Check

| Principle / gate | Before research | Post-design evidence |
| --- | --- | --- |
| Readable cohesive code | Design: domain, transport and adapters separated | Narrow interfaces, dependency checks and explicit assembly required; runtime evidence pending |
| Meaningful automated tests | Pass: acceptance behavior defines test scope | Differential, recovery, SDK parity, UI and load scenarios |
| Explicit interfaces and failures | Pass: contract-first design required | OpenAPI, bundle JSON schema, typed errors, state machines |
| Controlled complexity | Pass: no speculative microservices | Control DB and coordinator justified by retries with an unchanged database schema |
| Reproducibility and documentation | Pass: checksum-pinned release artifacts, metadata model sources and lockfiles planned | Research pins, fixture manifest requirements, quickstart |
| Scope and compatibility | Pass: user extension incorporated | Spec/checklist synchronized; certification gates remain explicit |
| Portable configuration and paths (v1.1.0) | Design: one typed loader per setting owner, explicit path bases and injection | Q01–Q08 relocation/configuration/boundary evidence required; not yet implemented |

No constitution exception is required. Passing these design gates does not mark product
acceptance tests as passed. Unverified database or file behavior blocks implementation release
gates rather than being treated as an approved deviation.

## Project Structure

### Documentation (this feature)

```text
specs/001-openmis-foundation/
├── spec.md
├── plan.md
├── research.md
├── data-model.md
├── quickstart.md
├── tasks.md
├── checklists/requirements.md
└── contracts/
    ├── openapi.json
    ├── model-bundle.schema.json
    ├── api-semantics.md
    ├── clients.md
    ├── compatibility.md
    ├── configuration.md
    └── schema-governance.md
```

The generated [task breakdown](tasks.md) orders implementation and acceptance work by
user story. Tasks remain unchecked until their implementation and evidence gates pass.

### Source Code (repository root)

Target layout; crate/package entry points, build tooling and deployment templates now
exist. Most product modules and all runtime compatibility fixtures remain to be implemented.

```text
Cargo.toml / Cargo.lock / rust-toolchain.toml
crates/
  domain/             # entities, validation, authorization and use-case rules
  contracts/          # shared wire DTOs and contract checks
  compatibility/      # versioned SQL/history/file-layout adapters
  coordination/       # durable operations, transaction/file participants, recovery
  server/             # HTTP endpoints, auth adapters, worker entry point
  sdk/                # public openmis-client async and blocking API
  ui/                 # shared Leptos WASM routes and model forms
  desktop/            # Tauri shell and narrowly scoped native file transport
python/
  openmis/            # public typed sync/async SDK
tools/
  bam_prepare/        # product/catalog pipeline only; not a steward task
  xtask/              # reproducible fixture, contract, UI and load runners
tests/
  contracts/ configuration/ architecture/ compatibility/ recovery/ ui/ load/
fixtures/
  manifests/          # release/source/database-schema/storage inventory, no real user data
dev/
  compose.yml         # isolated legacy/control/storage/identity test environment
pyproject.toml / uv.lock
```

**Structure Decision**: One service codebase with isolated compatibility and coordinator
modules; multiple deployable process roles share domain rules. UI crates share routes and
DTOs, but never gain direct database access. No duplicated validation in the Python SDK
beyond client-side convenience; the Rust service remains authoritative.

## Architecture and Operational Decisions

The following diagram shows runtime collaboration. Compile-time dependencies follow the
boundaries defined below and in the configuration contract.

```mermaid
flowchart TD
    Browser[Leptos browser UI] --> API[Axum API replicas]
    Desktop[Tauri Linux app and shared Leptos UI] --> API
    Rust[Rust SDK] --> API
    Python[Python SDK] --> API
    API --> Domain[Domain rules and authorization]
    Domain --> Coordinator[Durable coordinator and workers]
    Coordinator --> Legacy[Unchanged openBIS databases]
    Coordinator --> Files[Versioned DSS and AFS storage adapters]
    Coordinator --> Control[OpenMIS control database]
    API --> Control
    Prepare[Product metadata model preparation] --> Catalog[Supplied approved metadata model catalog]
    Catalog --> API
    Steward[Steward process and extension editor] --> API
    Review[Verified source-maintainer review] --> API
```

### Module boundaries and configuration

Keep the existing crate responsibilities explicit. Domain rules and wire contracts do
not import transport, SQL, filesystem or UI implementations. Compatibility and coordination
implement narrow interfaces and own native storage/durability behavior. Server entry points
load and validate settings, assemble dependencies and inject them; handlers translate the
public contract into shared use cases. UI/SDK code owns presentation and transport, with
server-enforced policy remaining authoritative. Automated dependency checks and focused
review enforce these boundaries; avoid global service locators and catch-all utility modules.

Server/worker configuration has one typed definition, with explicit options overriding
documented `OPENMIS_*` environment settings, then the selected file, then portable defaults.
Resolve relative root settings against that file's directory, or require an explicit
absolute base when no file is selected. Inject resolved path types, endpoint settings and
service handles; reusable libraries do not discover settings from global environment or
the working directory. SDK clients take explicit endpoint/options objects. Browser settings
and desktop profiles select deployment endpoints at runtime.

Separate configured native roots from OpenMIS-owned state, staging, cache, temporary and
resource locations. Preserve native layout rules inside versioned adapters; use platform
and package resource APIs for desktop preferences/assets. Reject invalid or conflicting
settings before admission, without probing by modifying research data. Reconcile existing
scaffold examples and scripts during their owning tasks, including the current
`dev/openmis.fixture.toml` paths that assume a repository-root launch. Existing setup passes
do not certify the new requirements.

Document settings, source precedence, path bases, ownership and permitted constants as
specified in [configuration.md](contracts/configuration.md). Test the same artifacts on
two isolated deployments, with alternate roots/endpoints, spaces/non-ASCII path names,
unrelated working directories and read-only application directories. SDK/client packaging
must also work with the checkout absent. Enforce Q01–Q08 before release.

### Compatibility and transactions

Use adapters pinned to the release artifact and verified fixture, with a manifest of
database objects and semantic behaviors. Combine bundled source inspection with native
observations; obtain additional source only where needed to resolve specific gaps.
Compare reads first; enable each mutation only after its upstream differential and
round-trip cases pass. Do not equate compatible table names with compatible behavior.

Pure file rules and snapshot manifests live in `domain::files` and `domain::snapshots`.
The `openbis_7_0::afs` adapter owns native reserved paths, per-file snapshot locations
and lifecycle effects, using the pinned AFS library and native API observations in
`fixtures/manifests/openbis-7.0.0-afs-lifecycle.json`. Version tokens remain opaque;
availability is separate from lifecycle. Copying a file and copying a directory have
different native history effects. Coordinated I/O must preserve those differences,
and native purge can make a previously retained version unavailable. Pure validation
does not authorize storage access or complete a publication operation.

All durable mutations follow the coordinator state machine in data-model.md. A legacy
database transaction, control receipt and file movement are separate resources; the
plan includes a real coordinator and file recovery participant. Resolve commit decisions
before exposing success. Resource reads respect publication barriers during cross-resource
completion. Handover refuses unresolved transactions and journals.

### Concurrency and resource budgets

Initial configurable defaults per API replica: 12 legacy DB connections, 8 control connections, 128 active
ordinary requests, and 16 concurrent file streams. Workers have separately capped pools.
Keep the aggregate within the deployment's database connection budget; autoscaling must
not multiply pools without recalculating it. Set database statement/lock deadlines,
bounded queues and explicit 429/503 backpressure. Move CPU-heavy normalization and model
comparison into bounded worker jobs, not async runtime request threads.

Use row-level locking/transactional checks for writes and revision tokens for client
conflicts. API replicas enqueue mutations without holding legacy mutation credentials.
Coordinator ownership is enforced through database-generation roles and verified session
termination on every participant, plus exclusive writable-storage ownership, as defined
in contracts/compatibility.md. A control-store lease alone is not a takeover fence.

### Search and file transfers

Use typed filters, stable keyset pagination and allowlisted sort fields. The control
database can maintain derived search projections and indexes, driven by completed
operation events. Check canonical authorization and predicates before returning matches.
Rebuild after legacy activity; report indexing status rather than silently omit records.

The pure domain search module owns expression limits, compatible typed predicates,
exact decimal/JSON comparisons and stable scalar ordering. The server boundary uses
the existing Chrono dependency to normalize dates and RFC3339 instants before domain
comparison; no clock or transport dependency is added to the domain. Cursors use the
existing shared opaque-token store and retain a projection identity/source revision
within a generation. Changed anchors require restarting the page sequence, avoiding
large text copies in bounded cursor records. See api-semantics.md for field mappings,
null ordering and non-finite numeric semantics.

Search and file-extension migrations append as `0028_search.sql` and
`0029_file_extensions.sql`, followed by `0030_snapshot_deletions.sql` for immutable
group retirement, then `0031_transfers.sql` for immutable transfer identities,
chunk receipts and whole-file verification records. `0032_transfer_publication.sql`
retains completed resource identities independently of expiring operation bodies, and
`0033_transfer_result_intent.sql` retains immutable private recovery verification input.
`0034_file_identities.sql` adds opaque mutable-file IDs, retained filesystem-object
aliases and publication-controlled current bindings. Object identity requires native
filesystem birth time in addition to filesystem/inode identity; unsupported mounts
fail closed. Path reuse never transfers an existing description to a new file.
`0035_transfer_stopping.sql` records immutable cancellation/expiry intent and permits
the corresponding terminal transfer state only after verified ABORT publication.
`0036_transfer_staging_lookup.sql` indexes private chunk tokens for fenced cleanup.
`0037_snapshot_version_lookup.sql` indexes captured file-version references for bounded
download resolution without fetching every full manifest.
`0038_file_mutation_intent.sql` retains immutable private native verification input
and receipt templates for mutable-file workers and restart recovery. Its runtime
principal can insert/read intent but cannot update or delete it.
Annotation events and snapshot manifests publish atomically
with the completed operation receipt, using sealed pre-decision intent for recovery.
`0039_search_field_revisions.sql` tracks completed property edits in the control
store. Typed queries recheck the fields that can affect their results, all broader
publications and the exact records they read. Free text and capability reporting
retain installation-wide readiness checks.
The earlier planned numbers 0005/0006 are already used by coordinator decisions and
outcomes; existing applied migrations must not be renamed or rewritten.

Transfer sessions use 8 MiB chunks, bounded streaming and resumable offsets. Files are
staged outside committed legacy paths, then published under a recorded storage transaction.
Uploads, downloads, snapshots and cancellation are available through every client.
Do not buffer a whole file or wrap a file transfer in a long-lived SQL transaction.

AFS operation planning uses complete, bounded owner inventories and explicit version
preconditions. Native snapshot/cache moves, trash collisions and directory merges
are ordered effects of one coordinated operation. Recovery must preserve that order
and recognize completed steps before replaying later changes to the same path.
The verified 7.0.0 initial-owner placement convention uses the already locked
`md-5` 0.11.0 library only for native path sharding; integrity verification remains
SHA-256. Existing native locations are always read verbatim from the catalog.

### Authentication and deployment boundaries

Reuse configured enterprise identity through established OIDC/LDAP adapters and map the
result to the existing openBIS identity; fixtures use a reproducible test identity provider.
Preserve configured project/group authorization and internal-type restrictions. Missing
provider support blocks that installation's certification. Do not grant the first login
administrator rights implicitly.

Browser sessions use same-origin secure cookies and CSRF protection. Desktop/SDK sessions
use bearer credentials obtained through supported login flows; the desktop uses OS
credential storage and a narrowly scoped bridge. No client receives database credentials.
Actual host credential fencing and service stop/start remain operator actions; the public
API coordinates and reports their evidence, never accepts arbitrary shell commands.

## Delivery Order and Acceptance Gates

1. **Reproducible baseline:** Pin the openBIS 7.0.0 release tarball, inventory bundled
   sources and installer payload, and freeze the BAM revision. Verify the installer/runtime
   requirements, then extract database schema versions, checksums, triggers, file layout,
   effective rules and storage dependencies from the isolated native installation.
   Compile native/WASM/desktop dependencies and freeze lockfiles.
   Establish configuration/path tests and automated dependency checks before service
   initialization; complete foundational Q01–Q08 cases as their components become available.
2. **Read-only compatibility:** Verify complete entity/value/access/history/file inventory,
   including 7.x arrays/JSON, internal protections and shared object placement.
3. **Durable write slice:** Complete coordinator and fencing recovery tests, then one
   create/edit/history round trip. Add all other writes only with differential evidence.
4. **Data model composition and metadata models:** Ship the verified BAM catalog and second
   provider fixture; implement workflow nodes and dependencies, metadata bindings at every
   node, revision-pinned process definitions, proposal editing and
   source review. Approval by BAM maintainers is required for BAM-based extensions.
   Verify exact review/content binding before compatibility checks and atomic activation.
5. **All clients:** Implement the complete contract, SDK parity, shared browser/desktop
   workflows, identity administration and immutable/mutable file workflows.
6. **Certification:** Run all acceptance cases on openBIS 7.0.0, accessibility/usability
   sessions, load profiles, replica-loss tests and the complete Q01–Q08 architecture and
   portability matrix. Publish supported matrix only after pass.

The BAM date-range validation rule body and verified native database schema and storage fingerprints
are specific first-milestone evidence requirements. Their absence is not grounds to
invent a rule, skip a category, or advertise full compatibility.

## Supplied Metadata Models and Source Governance

The product/catalog pipeline prepares metadata models; data stewards use the supplied catalog
to compose data models through process definitions. Workflow changes and bindings that reuse
approved metadata definitions are local process revisions. Additions or changes to the
reusable metadata definitions become inactive proposals and require approval
from the affected source maintainers. BAM-based metadata changes require BAM maintainer approval;
local administrator review is insufficient. Process composition that reuses unchanged
approved definitions does not require upstream review.

Store catalog manifests, immutable published process revisions, proposal revisions and
verified review evidence in the control database. Governance is enforced at the service
commit boundary and in every client. Raw bundles cannot enter the direct activation path.
Provider withdrawal preserves existing published processes and their pinned approved
artifacts, including new guided submissions and staged dataset finalization. Current
native/access checks still apply; changed metadata definitions still require approval.
See [schema-governance.md](contracts/schema-governance.md) for states, responsibilities,
review evidence and acceptance cases. This adds process design, not an automation engine.

## Design Validation

- OpenAPI validated against the official OpenAPI 3.1 JSON schema: 74 paths, 96 unique
  operations and 129 reusable JSON schemas.
- All 864 references across the API and bundle JSON schemas resolve. Fifteen positive and
  negative JSON schema cases cover bundle references, approved-source selection, process
  results and proposal requests. Raw bundle activation, caller-supplied approval,
  reviewer identity, authority assignment and override flags are rejected by the JSON schema.
  These checks validate request structure; actual source verification and enforcement
  remain implementation acceptance work.
- The client contract lists every public operation for Python and Rust. This verifies
  documented coverage, not SDK implementations that have not yet been written.
- Markdown structure, local links and requirement numbering were checked: 7 user stories,
  37 requirements and 16 measurable outcomes. Spec Kit resolves all planning artifacts.
- The normative terminology and API/UI mapping distinguish data-model composition,
  reusable metadata definitions, research workflow nodes, and database/JSON schemas.
  Contract descriptions were clarified without changing serialized fields or operation IDs.
- Application builds, compatibility fixtures, usability studies and performance tests
  remain implementation acceptance work. No such result is claimed by this plan.

## Complexity Tracking

No constitutional violations. Required complexity and rejected simpler options:

| Choice | Why needed | Simpler alternative limitation |
| --- | --- | --- |
| Separate control database | Keep the legacy database schema unchanged while sharing durable state | Process memory loses recovery; legacy tables alter the database schema |
| Durable transaction/storage coordinator | No duplicate or half-published effects across databases/files | Independent commits cannot establish atomic outcomes |
| Shared WASM UI plus native bridge | Browser and Linux parity with bounded local transfers | Separate UIs drift; whole-file WASM buffering does not scale |
| Typed derived search projection | Fast property search without changing legacy indexes | Unbounded legacy scans cannot support the stated load goal |
