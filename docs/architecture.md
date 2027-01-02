# Module ownership and required checks

The server entry point loads configuration once and assembles concrete dependencies.
Libraries receive immutable settings and narrow interfaces. The domain owns research
policy; it does not discover services, read environment variables, or import adapters.
The [configuration contract](../specs/001-openmis-foundation/contracts/configuration.md)
defines the complete requirements. The current checks establish structural boundaries;
they do not imply that unfinished services or configuration behavior are implemented.

| Package | Owns | Allowed internal dependencies |
| --- | --- | --- |
| domain | Entities, policies and use-case interfaces | None |
| contracts | Public DTOs and wire validation | None |
| compatibility | Versioned native SQL, history and file interpretation | domain |
| coordination | Control state, transactions, recovery and publication | domain, compatibility |
| server | Dependency assembly, HTTP, workers, provider integration | domain, contracts, compatibility, coordination |
| client | Public API transport and client options | contracts |
| ui | Shared browser/desktop presentation | contracts |
| desktop | Packaging, profiles and narrow native bridges | ui, client, contracts |
| xtask | Development fixtures, contract/architecture checks and acceptance orchestration | Explicit workspace packages as needed |

Domain external dependencies are restricted to serialization and error representation
(`serde`, `serde_json`, `thiserror`); additional libraries require an explicit policy
change with their purpose. Contracts use Serde and offline JSON Schema validation.
UI/client/desktop dependencies may not include native database libraries. Adapters and
coordination may not import UI or HTTP routing/client implementations. The server may
serve packaged assets without importing the desktop/UI runtime. Runtime, build, dev,
target-specific, workspace-inherited and renamed dependencies are checked.

`xtask architecture check` parses package manifests and Rust syntax. It rejects forbidden
dependency edges and direct/grouped environment, filesystem, network or process access in
domain/contracts. Domain build-input macros are also rejected. It scans maintained Rust,
Python, shell and deployment configuration for machine-root and URL literals; each finding
needs an exact file/literal entry and explanation in
[constant-reviews.json](constant-reviews.json). Stale reviews fail. There are no wildcard
application exclusions. The native reference runner's private network and source-download
protocols have explicit ownership and evidence; they are not product deployment defaults.
Caches, extracted references, generated runtime artifacts and local credentials are outside
the first-party source roots. Generated contract source is still inspected.

Syntax and literal checks support review. They cannot prove the absence of duplicated
business policy, service lookup hidden behind arbitrary macros, or indirect side effects.
Review constructors, public interfaces and call paths for those properties. Q01–Q06 tests
remain necessary; Q08's BAM workspace limitation is completed by its owning later task.

## Contract and operation coverage

Operation transport, current target visibility, receipt rendering and control persistence
have separate boundaries described in [operations.md](operations.md). Native target adapters
remain required before an operation kind's results can be exposed.

`xtask contract validate --scope schemas` checks generated DTO freshness, local schema
references, the independent wire corpus, and exact operation/ownership inventory. The
generator uses Python 3 and rustfmt from PATH; `--rustfmt` can select an explicit formatter
when running the generator directly. `--root` selects a checkout for either xtask check.
Without it, xtask locates a checkout among its executable's ancestors. Installed tooling
outside that tree must supply `--root`; application components never use this discovery.

[operation-coverage.json](../tests/contracts/operation-coverage.json) enumerates all
96 operation IDs, method/path/result mappings, primary owners and applicable stories.
Unimplemented bindings remain null and unimplemented cases remain empty. Add exact
source file/symbol references when handlers, four SDK methods and positive/negative cases
exist. The check verifies those references but does not claim that cases have executed.
Executed conformance and recovery evidence is a separate acceptance requirement.

`--scope foundation` and `--scope US1` through `US6` check the selected server/case
slice; `US7` additionally requires all four client surfaces. `--scope full` (the default)
requires every operation, handler, client surface and positive/negative case. It fails
while any are missing. Story checks never establish full-release coverage.

`make check` and `make check-core`, locally and in CI, invoke architecture and schema
checks alongside the registered tests. Full coverage is a release gate, not a way to
declare incomplete product work successful. Configuration tests introduced by T013
remain expected failures until T017 implements their behavior.

## Authorization snapshots and transaction boundaries

`domain::authorization` owns research-record role/scope checks, hidden-resource
non-disclosure, metadata administration boundaries, target/file-owner checks and
operation-result visibility. It takes an explicit current identity/grant snapshot and
time. It has no database, clock or environment access. Read, edit, delete and freeze
rights are distinct; a general record write check does not authorize metadata changes.

The 7.0 adapter reads direct/group grants and validates native role/scope combinations.
`AccessDirectory::current` uses a read-only repeatable-read transaction. Mutation and
recovery callers use `current_in`/`authorize_in` with their canonical transaction after
acquiring identity/resource locks; they must never reuse login-time grants. The coordinator
retains native locks and rechecks authorization before preparation; writer fencing is
implemented separately. Reader publication uses durable scopes and revalidated versions.
Later entity adapters add native lifecycle/type/capability rules
before writes can be advertised. These foundation checks alone do not certify every
entity operation or native configuration.

The role hierarchy was inspected directly from the pinned server JAR using
`tools/InspectOpenbisRoles.java`; native sample authorization annotations distinguish
PROJECT_USER edits, PROJECT_POWER_USER deletion and SPACE_ADMIN freezing. Shared reads
were also observed through the native API as the seeded space observer. The documented
fixture policy enables project authorization for `.*`; unsupported custom matching
policies fail configuration. No special user-name-based system/admin bypass is added.

## Durable operation identities

The coordination store accepts a principal-scoped idempotency key and a canonical request
identity (operation, target, payload and preconditions). It sorts JSON object keys explicitly
and preserves exact numbers before computing a standard SHA-256 digest. The first accepted
request persists its allocated result references and complete resource-key set. These are
opaque, namespaced references supplied by the owning adapter; native identity allocation
remains the versioned adapter's responsibility.

A per-key PostgreSQL transaction lock serializes concurrent admissions across replicas.
Replay lookup precedes fresh precondition validation, write-owner checks and capacity
admission. Fresh admission takes a caller-supplied validation callback: the owning
coordinator must acquire canonical locks there and retain them through preparation,
without committing business changes. The short global pending-capacity lock is acquired
only after validation, avoiding holding it while waiting for native resource locks.
This callback contract does not itself implement canonical locking or writer fencing.

Operation transitions use the declared state graph, revision comparison and installation
epoch. Commit/abort transitions require a crate-private decision permit; terminal transitions
also require a publication permit. Only the later durable decision/resolution modules may
construct those permits. This prevents a caller from supplying a boolean "committed" claim.
No mutation endpoint or worker is enabled by operation persistence alone. Current native
visibility must still be checked before the server exposes an operation or replayed result.

Completed response bodies and request payloads can be pruned in bounded batches after
seven days. Principal/key, request digest, targets, allocated references and stable result
identity remain permanently. Database guards reject ordinary deletion, identity changes,
decision reversal and terminal-state restart. Explicit installation decommission owns
removal of the whole control database; expiry never makes a key reusable.

## PostgreSQL participant protocol

Participant admission must be part of the same control transaction as a fresh operation
intent. It records the complete participant set and reserves the shared cluster prepare
budget before the operation is accepted. A PostgreSQL cluster is identified by its
verified system identifier, so aliases or multiple databases cannot multiply capacity.
Connections use explicitly selected non-superuser generation roles; schema ownership and
role-management privileges remain outside workers. The API process receives no such
credentials.

`PgInventory` verifies every explicitly configured database before returning a usable
inventory. It rejects duplicate resource names, aliases of the same cluster/database,
and inconsistent cluster prepare budgets. The future worker composition root must derive
the complete configured list from the pinned installation inventory; it may not silently
omit an unavailable auxiliary database. Participant drivers verify their database, login
role, cluster identity and prepared capacity on connection and admission. No participant
connections are assembled by the read-only API startup path.

A participant records its full native `xid8` before `PREPARE TRANSACTION`. Preparation
must be observed in `pg_prepared_xacts` with the expected global transaction ID, database
and owner. A durable COMMIT requires every declared participant to be prepared; ABORT
may be chosen before that boundary. The decision is inserted in an ordinary control
transaction and is immutable. It must remain readable while native transactions are
prepared. Resolution uses separate sessions and never reruns business mutations.

A missing prepared transaction is not evidence of its outcome. PostgreSQL's recent
transaction-status function can distinguish committed, aborted and still-running work
using the recorded full transaction ID. An absent/old status remains unknown and blocks
completion; a status contradicting the durable decision is an integrity incident.
Resolution persists the observed native transaction outcome. A separate control connection
can retrieve the immutable decision and its intended result without the original request.
Concurrent repeated resolution does not repeat the business SQL. Abandoned unprepared
transactions close their physical connections instead of returning open transactions to
the pool. Large intended response bodies remain on the prunable operation receipt; the
immutable decision retains only their digest and stable result identity.

The coordinator requires native business-result verification after participant resolution.
Recovery requires actual former-owner fencing before these observations authorize takeover;
publication is a separate atomic control transaction after native result verification.

Protocol references: [PREPARE TRANSACTION](https://www.postgresql.org/docs/18/sql-prepare-transaction.html),
[COMMIT PREPARED](https://www.postgresql.org/docs/18/sql-commit-prepared.html),
[prepared transaction inventory](https://www.postgresql.org/docs/18/view-pg-prepared-xacts.html),
and [transaction and cluster identity functions](https://www.postgresql.org/docs/18/functions-info.html).
Seven real PostgreSQL integration tests exercise this protocol in two scratch databases,
including a deliberately contradictory outcome retained in a separate incident database.
They do not certify stale-owner fencing, native business mutations or publication.

## Writer-generation ownership

The coordination fencing module separates privileged database changes, managed process
retirement and the durable ownership boundary. Only verified driver outputs can complete
a fence. The `xtask fence` composition root loads explicit operator settings and private
URL files; no API route assembles these capabilities. Its control session lock serializes
installation controllers, and its control transaction records a complete fence before
advancing the recovery epoch. Ordinary writes remain blocked until the coordinator's
separate recovery/publication checks finish. Tokio process support provides bounded local
runtime execution; the development CLI depends on coordination to use these same checks.

The tested local Podman profile, DBA/recovery role separation, descriptor exclusion,
configuration, failure behavior and remaining deployment limits are documented in
[writer-fencing.md](writer-fencing.md). Production generation creation, initial openBIS
handover remains separate. Fenced recovery uses the persisted proof; publication verifies
its current epoch before completing a receipt.

## Storage participant boundaries

The storage driver separates control-store reservations, normalized intent construction,
descriptor-based filesystem access and durable journal replay. Roots and limits are
injected. Its runtime dependency on Rustix supplies safe Linux descriptor, mount, rename,
locking and ownership operations; no unsafe Rust is introduced. Path leases bridge fresh
precondition checks and control admission, with persistent claims retained until
coordinated publication. Bulk data copying uses bounded blocking workers. Their budget
and file leases remain held if an async caller disconnects.

Only a persisted decision and current enabled or verified recovery ownership can resolve
a participant. The storage outcome does not construct an operation-completion permit.

## Mutation orchestration

`coordinator` owns validation/intent/prepare/decision ordering and active-generation
resolution. `recovery` reads persisted intent after verified fencing and cannot rerun
application mutations. Native result checks are injected through a read-only verifier;
opaque resolution proofs still require coordinated publication before success. The
inventory, locking and failure contracts are documented in
[mutation-coordinator.md](mutation-coordinator.md).

The publication module owns durable query/read barriers, bounded optimistic read validation,
atomic terminal receipts and read-only pinned file capabilities. Shared query scopes allow
independent native writes while preventing partial search results. Reader services must
declare the same affected domains as their mutation adapters; no public capability is
enabled merely by adding the foundation interface. See [publication.md](publication.md).

The jobs module owns durable admission requests, operation links, generation/attempt leases,
progress and bounded shared capacity. The server worker owns only local execution slots and
registered handler dispatch. Expired claims require actual fencing before takeover; recovery
claims cannot provide fresh business input. The executable currently registers no native
mutation handlers. See [jobs.md](jobs.md) for admission, deadlines and recovery ordering.
Unknown outcomes retain the decision, backups and reservations. The detailed layout,
metadata limits, retention responsibilities and evidence scope are documented in
[storage-participant.md](storage-participant.md). Worker assembly must validate the
complete storage inventory; the read-only API still assembles no mutation drivers.

## Standalone installation boundary

The entry point selects a deployment before loading any native manifest or
opening native connections. Configuration inspection does no network or
filesystem provisioning. The server owns local paths, credentials, the ID
binding, process locks and provider discovery. The coordination crate owns
the maintenance reservation, ordered name locks, pair verification, control
registration, live worker admission and durable operation lifecycle. The
standalone research adapter owns its SQL migrations, enrollment, access and
space rows. The domain validates identity, normalized codes and authorization.

A pre-existing PostgreSQL maintenance database retains the reservation across
loss of either target. First setup publishes research readiness before control
readiness. Attachment checks the persisted identity on both sides. No native
release descriptor, Java service, storage broker, catalog or search service is
needed. The API reads through the publication barrier and uses the existing
authenticated HTTP contracts. Only a worker opens the research participant.
An operation links its job and durable intent before acknowledgment. A
committed save becomes readable after result verification and publication.
See the [startup protocol](../specs/002-standalone-startup/contracts/startup.md)
and [standalone recovery](operations.md#standalone-recovery).
