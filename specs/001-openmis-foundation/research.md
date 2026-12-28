# Research: OpenMIS Foundation

Date: 2026-12-27; release-bundle and engineering decisions updated 2026-12-28.
Decisions below are planning decisions, not verified compatibility or
performance results. The research considered the expanded spec, constitution v1.1.0,
and the user's confirmed Linux desktop and controlled-handover requirements.

## R1. Compatibility targets and evidence

**Decision:** Use `openbis-7.0.0-openmis-null-array-history-1` as the required implementation
and behavioral reference: the downloaded `openbis-release-7.0.0+1782999440.tar.gz` plus
the user-approved local history-reader fix. Consult the bundled sources and patch source
together; run the patched native installation as the behavioral oracle. Pin the upstream
archive and effective server separately through
[sources.lock.json](../../references/openbis/sources.lock.json), the
[patch manifest](../../fixtures/manifests/openbis-7.0.0-null-array-history.json) and
[patched candidate profile](../../fixtures/openbis-7.0.0/compatibility-profile.patched.json).
Defer 7.1.0 and other releases; they are not initial acceptance gates. Never treat an
arbitrary 7.x installation as automatically supported.

| Target | Immutable inputs | Fixture database and evidence |
| --- | --- | --- |
| 7.0.0 + local null-array history patch 1 | Original release tarball plus the exact patch manifest and patched server digest | PostgreSQL 18.7; patched fixture and patch-specific checks verified; OpenMIS compatibility pending |

**Reason for the required patch:** The original Java history reader dereferences null
array elements. The local fix preserves null elements for string, integer, real and
timestamp arrays; all four native API probes and 18 binding checks pass. Keep the
original release and failed observations as provenance. Do not copy that defect into
Rust, suppress affected history, or change stored values to satisfy a test. New
compatibility evidence must identify the effective patched build; patch verification
alone does not satisfy the wider acceptance gates.

**Available evidence:** The release bundle is downloaded and checksum-verified. Nested
API packages contain 3,377 Java API/shared source entries (1,261 unique paths), 65 Python client files and 1,021
JavaScript client files. The Java source ZIP has been extracted with a separate digest;
see [api-sources.json](../../references/openbis/api-sources.json). The installer tarball
contains `openBIS-installer.jar` and launcher/configuration files. T009 inventoried the
JAR and all seven service packs; the extracted WAR supplies 1,197 SQL files. Complete
server/repository source coverage has not been established.

**Rationale:** This local, reproducible artifact allows source inspection and reference
installation work to proceed. A complete Git checkout or Software Heritage snapshot is
optional supplementary evidence for specific missing behavior, not a global prerequisite.
The upstream tag commit retained in sources.lock.json is an expected identity for those
optional references; its correspondence to this release build has not been verified.
Do not fill a verified `source_commit` field from that tag assumption.

The archived tag's README names PostgreSQL 18, while its placeholder RELEASES file names
17. Inspection now resolves this: the bundle's database library defaults to accepted
majors `11 15 18`; Java class-file major 65 requires Java 21. Runtime probes verified the
pinned Temurin 21.0.13.1+2 and PostgreSQL 18.7 images without a native version override.
See [the runtime manifest](../../fixtures/manifests/openbis-7.0.0-runtime.json).
No numerical database schema revision is asserted here. Inventory bundled migration/schema
resources and observe native version records, triggers/functions, database structure,
file layouts and effective behavior in the isolated installation. These results become
the compatibility manifest; until required differential, round-trip and recovery tests
pass, 7.0.0 remains a candidate, not a certification. Missing behavioral evidence blocks
the affected capability even when the archive is available.

The previously retrieved 7.1.0 bundle and source pin remain optional references under
`deferred_releases`; no 7.1.0 fixture is required initially.

**Alternatives considered:** Requiring the unavailable complete source archive would
unnecessarily block inspection of the local distribution. Supporting all historical
releases or following a moving 7.x branch would make the compatibility promise untestable.

Evidence: [release provenance and inventory](../../references/openbis/release-bundles.status.json),
[bundled source inventory](../../references/openbis/api-sources.json), and
[optional archive status](../../references/openbis/software-heritage.json).

## R2. Rust application boundaries

**Decision:** One modular Rust service, runnable as API and worker processes from the
same codebase. Use explicit, version-specific SQL adapters, shared domain rules, and a
single public HTTP interface. No automatic migrations against openBIS databases.

| Component | Selected research baseline |
| --- | --- |
| Toolchain | Rust 1.101.0, edition 2024 |
| Runtime / routing | Tokio 1.55.0 / Axum 0.8.9 |
| PostgreSQL adapter | SQLx 0.9.1 |
| UI / desktop | Leptos 0.8.23 / Tauri 2.13.1 |
| Rust client transport | reqwest 0.13.5 |
| Python client | Python >=3.11 / HTTPX 0.29.0 |

**Rationale:** Async I/O, bounded pools, and separation of domain rules from persistence
suit the existing database and multiple clients. These are individually documented
release baselines; their combined native/WASM/desktop build remains an implementation
gate. Freeze Cargo.lock and uv.lock after that build, without silently changing major
versions. The local toolchain currently reports Rust 1.97.1; this planning run does not
install the selected toolchain.

**Alternatives considered:** An ORM owning the database schema risks compatibility drift.
Microservices would add distributed boundaries before the product needs them.

Sources: [Rust](https://blog.rust-lang.org/2026/12/24/Rust-1.101.0/),
[Tokio](https://docs.rs/tokio/1.55.0/tokio/),
[Axum](https://docs.rs/axum/0.8.9/axum/),
[SQLx](https://docs.rs/sqlx/0.9.1/sqlx/).

## R3. Shared browser and Linux desktop UI

**Decision:** Leptos client-rendered WASM, built once as static assets. Serve it in the
browser and bundle it in a Tauri Linux shell. Use the same application routes and public
API, with a small desktop transport/file-dialog bridge. No privileged arbitrary-command
bridge or browser-only private server-function API.

Initial packaging targets x86-64 Ubuntu 22.04/24.04 and Debian 12, tested on X11 and
Wayland, using .deb and AppImage builds from the oldest supported baseline. Desktop
support requires the documented WebKitGTK/GTK runtime. Offline mutation is excluded.

**Rationale:** One UI implementation reduces drift in model-driven forms and accessibility.
A native Rust bridge streams desktop files without copying entire payloads into WASM.

**Alternatives considered:** Separate GTK and browser interfaces duplicate domain UX.
An Electron frontend adds another large runtime and does not advance the Rust constraint.
Tauri's Leptos example targets 0.6; implementation must adapt it to the selected 0.8 line.

Sources: [Leptos](https://docs.rs/leptos/0.8.23/leptos/),
[Tauri frontend guide](https://v2.tauri.app/start/frontend/leptos/),
[Linux prerequisites](https://v2.tauri.app/start/prerequisites/),
[Debian](https://v2.tauri.app/distribute/debian/),
[AppImage](https://v2.tauri.app/distribute/appimage/).

## R4. Full Python and Rust APIs

**Decision:** The OpenAPI 3.1.1 contract in contracts/openapi.json is the authoritative
operation catalog. Rust supplies async and opt-in blocking clients; Python supplies
sync and async clients. Both expose every public operation, including administration,
models, history, file lifecycles, and handover coordination. Generate or verify wire
types against the catalog and maintain idiomatic public wrappers and parity tests.

**Rationale:** A pure-Python transport library does not require native wheel builds to
contact the Rust server. Shared contract tests prevent browser-only capabilities.
Identifiers and large integral/precise numeric property values travel as strings.
Full API coverage does not imply legacy pybis wire compatibility.

**Alternatives considered:** A Python FFI-only client couples installation to a Rust
binary ABI. Separate independently designed APIs would create semantic drift.

Sources: [OpenAPI](https://spec.openapis.org/oas/v3.1.1.html),
[reqwest](https://docs.rs/reqwest/0.13.5/reqwest/),
[HTTPX releases](https://github.com/encode/httpx/releases),
[HTTPX async](https://www.python-httpx.org/async/).

## R5. Unchanged database and durable mutation outcomes

**Decision:** Keep canonical metadata in unchanged legacy databases. Put sessions,
operation intents, model provenance, jobs and derived indexes in a separate
openmis_control PostgreSQL database. Implement a durable transaction coordinator:
prepare all affected legacy database participants; record the irreversible decision
in an ordinary committed control-database transaction; resolve participants; then
publish completion. The decision log itself must never await its own prepared decision.

File mutations require a separate durable staged-storage participant, with recovery
and committed layouts matching the target release. A file journal is not automatically
covered by PostgreSQL transactions. Prevent reads from exposing half-published operations
by gating affected resources until all required participants have resolved.

**Rationale:** A control-store idempotency receipt and a legacy write cannot be made
atomic through best-effort dual writes. Retries must find the original operation, not
repeat SQL. Prepared transactions require bounded capacity, prompt resolution, fenced
recovery ownership, and crash tests. No success is exposed while the outcome is uncertain.

**Alternatives considered:** Adding receipt columns/tables to the legacy database breaks
the database schema constraint. Treating an ambiguous outcome as failure and replaying risks
duplicates. A permanent single-node filesystem log would prevent horizontal recovery.

Source: [PostgreSQL prepared transactions](https://www.postgresql.org/docs/18/sql-prepare-transaction.html).

## R6. openBIS 7.x files and handover

**Decision:** Implement Rust adapters for immutable DSS datasets and mutable AFS entity
files. Include versioned content, snapshots, trash, storage identifiers, and configured
auxiliary databases in the fixture inventory. Drain all old journals before takeover;
use separate OpenMIS staging and finish it before handing storage back.

**Rationale:** AFS depends on AS integration and shares storage with DSS; retaining an
unmodified Java file service while stopping AS is not an established replacement design.
New 7.x property arrays, JSON, uniqueness, internal-type protections and metadata also
belong in compatibility tests. File layout alone does not establish semantic equivalence.

Handover disables outgoing writers and automatic restarts, drains operations, resolves
prepared transactions/journals, fences database credentials or network access, terminates
residual sessions, and transfers writable storage ownership. A shared application-family
epoch coordinates OpenMIS replicas. An advisory lock alone cannot fence openBIS.

**Alternatives considered:** Import/export loses direct compatibility. Keeping two
applications writing concurrently contradicts the confirmed scope.

Sources: [changelog](https://openbis.readthedocs.io/en/7.x/system-documentation/changelog/CHANGELOG.html),
[AFS configuration](https://openbis.readthedocs.io/en/7.x/system-documentation/configuration/afs-server/configuration.html),
[files](https://openbis.readthedocs.io/en/7.x/user-documentation/general-users/data-upload.html),
[upstream transactions](https://openbis.readthedocs.io/en/7.x/software-developer-documentation/apis/java-javascript-v3-api.html#two-phase-commit-transactions-as-and-afs-no-dss),
[advisory locks](https://www.postgresql.org/docs/18/explicit-locking.html).

## R7. BAM metadata model ingestion

**Decision:** Pin BAM masterdata v0.20.0 at
97ed0e97f6d0a257fd1654fbe2f6bc1244e44b14, using datamodel/v0. A trusted uv-managed Python
preparation tool produces the declarative bundle in contracts/model-bundle.schema.json.
Rust validates and applies that bundle through the trusted catalog. Preparation is an
OpenMIS product/release responsibility; stewards receive available metadata models rather than
running the adapter. Treat v1 as a different model generation.

The source-verified upstream export invocation is:

```bash
bam_masterdata export_to_json --python-path ./bam_masterdata/datamodel/v0 --export-dir ./artifacts/bam-v0 --single-json true
```

It was inspected, not executed. The preparation tool must inspect source classes and
ancestry as well as export data: the exporter catches per-class errors and can continue.
Outer JSON keys are module basenames, not reliable entity-kind identifiers. Paths with
a component named tmp are skipped by the upstream traversal helper.

Static source inventory for v0: 220 object, 2 collection, 25 dataset and 185 vocabulary
definition constructors; 2,141 property assignments and 5,590 terms. These are **source
counts**, not validated runtime counts or final inherited-property totals. Compare an
independent source inventory with normalized output and fail on omissions.

Preserve declared ancestry, effective assignments, unit strings, source metadata,
previous-version links, ontology references, multivalued flags, type protections,
vocabulary/reference targets, generated-code settings and behavioral references.
DEFAULT_EXPERIMENT.date_range_validation is referenced without its executable rule body.
Verification of its exact behavior is a mandatory integration gate; do not invent or
drop the rule.

**Alternatives considered:** Hardcoding the catalog requires app releases. Executing
arbitrary uploaded Python in the server is unnecessary. Upstream JSON alone is not a
proof of completeness.

Sources: [pinned source](https://github.com/BAMresearch/bam-masterdata/tree/97ed0e97f6d0a257fd1654fbe2f6bc1244e44b14),
[definitions](https://github.com/BAMresearch/bam-masterdata/blob/97ed0e97f6d0a257fd1654fbe2f6bc1244e44b14/bam_masterdata/metadata/definitions.py),
[exporter](https://github.com/BAMresearch/bam-masterdata/blob/97ed0e97f6d0a257fd1654fbe2f6bc1244e44b14/bam_masterdata/metadata/entities_dict.py),
[collection rule](https://github.com/BAMresearch/bam-masterdata/blob/97ed0e97f6d0a257fd1654fbe2f6bc1244e44b14/bam_masterdata/datamodel/v0/collection_types.py).

## R8. Scaling and search

**Decision:** Bound request concurrency, database pools, CPU work, transfer buffers, and
job queues. Multiple API replicas share the control store; workers claim durable jobs.
Start with indexed canonical queries. Keep an asynchronously maintained typed search
projection in the control database where new indexes are allowed; never add performance
indexes to the legacy database schema without changing the compatibility promise.

Use committed-operation events for projection updates. Invalidate/rebuild after legacy
handover and before claiming search completeness. Always recheck current authorization
and query predicates against canonical records before returning results. Direct ID reads
remain authoritative while indexing; expose index readiness and block completeness claims
during a rebuild. No ACL decision is trusted merely because it was cached in an index.

**Rationale:** This permits indexed search without owning the legacy database schema. Database,
storage and recovery capacity still bound scale. Benchmarks must demonstrate the targets.

**Alternatives considered:** An external search cluster, broker and Kubernetes are
deferred until measurements show a need; none is required for the initial product.

## R9. Supplied metadata models and source review

**Decision:** Implement the user's corrected Story 2: stewards compose data models by
defining workflows and binding their nodes to OpenMIS-provided metadata definitions.
They propose extensions to reusable metadata models through an editor. Source
maintainers approve changes to their metadata models; BAM maintainers approve BAM-based changes.
This is the user's governance requirement for OpenMIS, not a claim about a newly
researched external repository policy.

**Rationale:** Packaging a metadata model is a product responsibility. Local process design
reuses approved definitions, while shared-definition changes need source ownership and
revision-bound review. Verified approval must cover exact candidate content and bases;
local administrators, renamed extensions and direct API calls cannot bypass it.

**Alternatives considered:** Requiring stewards to export and install model code assigns
them the wrong role. Treating every local process as an upstream metadata model change creates
unnecessary review. Allowing arbitrary bundle activation defeats mandatory source review.

Details and evidence gates: [schema-governance.md](contracts/schema-governance.md).

## R10. Product terminology

**Decision:** Use the user's meaning of **data model**: a research workflow and the metadata
associated with every node. **Workflow** denotes the process graph; **metadata model** denotes
reusable type/property/vocabulary definitions. A versioned **process definition** binds those
parts together. The definitions and usage rules in [the specification](spec.md#terminology)
are authoritative across documentation, UI labels and API descriptions.

**Rationale:** Calling BAM's reusable definitions a complete research data model obscures
the steward's work of composing the workflow and its metadata. Calling the combined
result only a metadata model loses its process structure. Database schemas, JSON schemas,
and actual recorded values also need separate names.

This is a terminology clarification, not a new execution engine or a separate storage
resource. Existing process and metadata-definition contracts represent the composition.

## R11. Maintainable boundaries and portable configuration

**Decision (2026-12-28):** Treat the openBIS distribution as a native behavior reference,
with legacy details confined to versioned compatibility adapters. Keep domain rules
independent of I/O implementations; assemble dependencies explicitly at executable entry
points. Use typed configuration, deterministic precedence, explicit path bases and
injected settings. Libraries do not silently consult process-global environment or assume
an installation/checkout directory. Preserve native stored references rather than
rewriting them to match an OpenMIS deployment layout.

**Rationale:** The user explicitly requires well-structured code without hard-coded
deployment paths. Independent component configuration and relocation tests make that
requirement observable, while dependency checks and review constrain architectural drift.
Portable defaults and evidenced protocol/native relative-layout constants remain valid;
deployment-specific paths and endpoints remain configuration. The BAM exporter's tmp-path
limitation belongs in its preparation adapter, with an explicit configured workspace and
diagnostic, not as a global OpenMIS path convention.

**Alternatives considered:** Reproducing upstream directory assumptions couples the
application to one installation. Scattered environment reads hide dependencies and make
tests interfere. A generic configuration/service-locator framework adds complexity beyond
the requirement. The selected design retains the existing crate boundaries and narrow,
explicit configuration interfaces.

The [configuration contract](contracts/configuration.md) defines Q01–Q08 and the required
evidence. The new rules are not implemented or validated by the existing setup smoke builds.

## Research conclusion

Product choices are resolved. Missing verified native database schema fingerprints, runtime BAM
inventory, the referenced validation behavior, architecture/configuration/relocation evidence,
and measured dependency/build/performance
results are explicit implementation evidence gates, not silently assumed facts.
