# Implementation status

Updated 2026-12-28. **54 of 150 tasks completed: T001–T054. T054 passes all nine native story groups (30 cases), and ordinary controller activation passes in both directions with the measured core-record profile. T019 has actual executors; all 21 recovery scenarios pass.**
Release-bundle inspection and the isolated native AS/DSS/AFS fixture are verified.
Native seeded lifecycle observations pass; shared wire/configuration/boundary tests are
registered. The wire, architecture, configuration and read-only server foundation now pass.
The release tarball remains the baseline; a full Git/Software Heritage tree is optional.
Product workflows and full native compatibility remain unfinished. The sections below record each task’s completion-time scope; later sections supersede earlier unfinished-status notes.

The 2026-12-28 engineering amendment adds NFR-001–NFR-004, SC-017/SC-018 and Q01–Q08
for module boundaries, typed configuration and portable paths. Constitution v1.1.0 governs
these requirements. T013/T015/T017 establish their foundation; later tasks cover clients,
tools and full relocation evidence. The server example now uses configuration-file-relative paths; client/resource portability
remains part of the unfinished tasks.
No product configuration/architecture/relocation acceptance result is claimed by the
reference inspection tooling or earlier setup checks.

## Completed setup

- Nine-crate Rust workspace with Rust 1.101.0, native/WASM/desktop dependency builds,
  Cargo.lock and separate domain, contract, adapter, coordinator, server, client, UI,
  desktop and development-tool boundaries.
- uv workspace and lockfile, Python package scaffolds, and the original Spec Kit Git
  revision preserved in the local `.venv`.
- Formatting/lint/type/test commands, CI configuration, ignore files, an isolated
  reference deployment template, and documented local environment setup.
- Typed development CLI with the planned command interfaces. Unimplemented commands
  fail explicitly rather than producing fabricated acceptance results.
- Separate unit/integration harnesses. Missing native reference evidence fails explicitly.

Build versions, package digests and setup results are in
[build-environment.json](../../fixtures/manifests/build-environment.json) and
[desktop-packages.json](../../fixtures/manifests/desktop-packages.json).
The desktop libraries were extracted locally; no system package installation or
package maintainer scripts were run. GUI execution and packaging remain later tasks.
Cargo currently reports unused dependency warnings in the unfinished boundary crates.

## T009 completed reference inspection

`references/openbis/.downloads/openbis-release-7.0.0+1782999440.tar.gz` is downloaded
and checksum-verified against [sources.lock.json](../../references/openbis/sources.lock.json).
It includes a Java API/shared source ZIP (3,377 Java entries, 1,261 unique source paths), 65 Python client files and
1,021 JavaScript client files; see [the source inventory](../../references/openbis/api-sources.json).
The extracted Java source ZIP has a recorded digest. The installer tarball contains
`openBIS-installer.jar` and launcher/configuration files. The JAR has 62,277 file entries;
its seven service packs contain 2,683 files. All were inventoried and hashed. The selected
API/client sources and license texts are extracted under `.downloads/inspected-7.0.0/`.
Duplicate ZIP names are retained separately; the repeated Java source paths have identical
contents. Server artifacts include compiled JAR/WAR files, configuration and plugins.

`tools/inspect_reference_archive.py` validates archive/member checksums, rejects unsafe
paths and links, stages extraction and preserves existing local edits. Sixteen tests cover
these behaviors, including duplicate/aliased ZIP entries. `tools/InspectOpenbisPacks.java`
reads the pinned IzPack payload into indexed blobs without running installer actions.
The verified real installer was read with locally extracted OpenJDK 21; no system package
changes were made. Full setup checks (`make check`) passed. Evidence is recorded in
`artifacts/acceptance/t009.json` and the linked source/tooling manifests.

Complete server/repository source coverage and the release build's Git commit remain
unverified. Optional source helpers support safe archive extraction and full Git tree
verification, with synthetic tests covering identity, unsafe paths and local-edit
preservation. The ETH host timed out and Software Heritage Vault job `423156540` was
pending at the last check; these observations no longer block tarball-based preparation.
Additional source may be sought for specific unresolved behavior.

The previous run stopped under T009's former complete-source requirement. Its historical
`artifacts/acceptance/setup.json` records that stop; this revised plan supersedes that
blocker without changing the recorded build/test results or task completion count.
No checklist review markers were changed. No extension hooks are configured.

## T010 completed runtime prerequisites

The packaged build identifies itself as `7.0.0:1782999440:clean`. Its database library
defaults to PostgreSQL majors `11 15 18`, resolving the documentation conflict in favor
of 18; server class-file major 65 requires Java 21. Pinned images verified Temurin
21.0.13.1+2 and PostgreSQL 18.7. A fresh temporary PostgreSQL cluster initialized, started,
answered a version query and stopped without network access or a version-check override.
The [runtime manifest](../../fixtures/manifests/openbis-7.0.0-runtime.json) and
`artifacts/acceptance/t010.json` record build, image and probe evidence.

Compose image settings and the PostgreSQL 18 volume layout are reconciled. The T010
manifest retains its historical pre-installation state; T011 records the subsequent
native installation. The broader control/identity Compose profile remains unfinished. The local rootless engine has one UID mapping and required
an unprivileged nested namespace for its probes. This does not certify filesystem fencing
or production ownership behavior.

## T011 completed native reference

`xtask fixture prepare` verifies the archive and selected service-pack digests, preserves
existing roots/containers, runs the native installer in a fresh isolated directory, creates
private credentials and starts PostgreSQL, AS, DSS and AFS. The AFS adopts the registered
DSS storage UUID. `fixture inspect` queries live catalogs and native authentication,
checks migration results and shared storage identity, and records schemas, constraints,
indexes, triggers, functions, sequences, configured scripts/types and storage journals.
The [fixture manifest](../../fixtures/manifests/openbis-7.0.0.json) records native versions
`213` (openBIS), `001` (messages), and `010` (path-info). Session tokens and credentials
are removed from exported evidence. The source commit remains unknown.

The Rust CLI embeds the Python reference driver; all host roots come from an explicit
configuration file. Preparation passed under a path containing spaces/non-ASCII text and
a changed native mount. Inspection also passed from `/tmp` using file-relative settings
and a relocated binary in a read-only directory. This is tooling evidence, not the full
Q03 product/client gate. Full `make check` passed (53 Python unit checks, five CLI checks),
and one Rust plus one Python integration prerequisite check passed. These prerequisite
checks do not assert OpenMIS compatibility. Evidence: `artifacts/acceptance/t011.json`.

The broader Compose control/identity configuration, production writer fencing and all
OpenMIS product behavior remain unfinished.

## T012 completed native seed observations

`xtask fixture seed` embeds the native observation driver and pinned seed profile. It
creates custom metadata definitions, all 16 inventoried value types, multivalued
references/vocabularies, a unique assignment and semantic annotation; records custom,
shared and project placements, relations, generated identifiers, history and native
delete/restore/freeze behavior; checks observer grants and protected internal types.
DSS physical/container/linked datasets and immutable bytes are observed alongside AFS
mutable files, snapshots, trash and unavailable paths. Repeated reads preserve observed
research state. Native API errors are checked rather than treating transport failures
as successful negative cases.

All 12 required scenarios passed on a fresh fixture. Each inspection retains a separate
snapshot; all retained hashes were verified after seeding. Existing seed attempts are
never overwritten. Full `make check` passed with 62 Python unit checks and five Rust CLI
checks; both integration prerequisite checks also passed. Evidence is recorded in
`artifacts/acceptance/t012.json`. Optional archive, imaging, proteomics and ELN plugin
profiles are not enabled or certified. These are native reference observations, not
OpenMIS differential acceptance.

## Resume

```bash
source dev/environment.sh
export OPENMIS_FIXTURE_CONFIG="$PWD/dev/local/fixture.json"
export OPENMIS_FIXTURE_MANIFEST="$PWD/fixtures/manifests/openbis-7.0.0.json"
cargo run --locked -p xtask -- fixture inspect --all
```

Continue with T018 authentication boundary tests and T019 recovery/fencing tests. The shared DTO and boundary tests
pass, including all 416 corpus cases in both generic validation and typed round trips.
Contract Clippy, WASM build, Python unit/lint/type checks and formatting pass. The registered configuration/HTTP tests pass. T017’s full check passed; the new T018
authentication boundary tests now pass; persisted session/HTTP integration remains T022. Evidence: `artifacts/acceptance/t013.json` and
`artifacts/acceptance/t014.json`.

T015 checks all 96 operation IDs, result mappings and ownership entries, verifies generated
DTO freshness and enforces the declared dependency boundaries. Nine packages pass; three
boundary tests and six CLI checks pass. Exact path/endpoint review entries are documented
in `docs/constant-reviews.json`. Full operation coverage correctly fails while handlers,
client methods and behavioral cases are missing. Evidence: `artifacts/acceptance/t015.json`. The test harness now uses the release bundle
SHA-256 and accepts an unknown source commit. No optional source-server recovery or full
archive download is required. Fresh preparation requires a new output root/container
prefix; see [native fixture configuration](../../dev/README.md).

Current local source/tooling checks are `make check` (with desktop libraries available).
Native integration, compatibility, GUI workflows, SDK conformance, performance and
participant-based usability have not passed and must not be inferred from setup checks.

## T016 completed control-store foundation

Embedded SQLx migrations create only the separately verified control database schema.
Migration-owner and runtime credentials are distinct; runtime connections check actual
identity and migration checksums. Initialization rejects privileged/mismatched principals
and non-control objects before DDL. Installation registration is durable/idempotent and
starts at epoch zero with openBIS active and OpenMIS read-only. No write-enabling
transition is exposed before fencing is implemented.

Three real PostgreSQL integration tests passed on a fresh separate container, including
rejection of the native database and a nonempty sentinel database. Native schema
inventories remained identical and neither rejected database acquired control objects.
The configured control root contains spaces/non-ASCII text and uses a different private
mount. Only the verified native/control fixtures remain active.
`tools/control_fixture.py` provides repeatable explicit preparation/testing; see
`dev/README.md` and `fixtures/manifests/control-fixture.json`. Clippy, architecture,
contract/freshness, formatting and Python checks passed. Evidence:
`artifacts/acceptance/t016.json`. Production ownership/fencing remains unverified.

## T017 completed read-only server foundation

One typed configuration path serves `config check`, `serve` and `worker`, with strict
precedence, explicit path bases, separate/redacted credentials, root ownership/overlap
validation and no native write probes. Native reader admission checks actual database
identity and rejects writable principals/reachable roles. Pools, bodies, concurrency and
deadlines are bounded. The server performs no migrations or installation registration.

Typed health/capability handlers and safe problem responses are registered. Capabilities
require authentication: provider/session integration remains T020–T022, so the positive
handler test uses trusted context injection. Only two foundation operations are declared;
no native/model features or write capability are advertised. Worker dispatch remains
disabled. JSON tracing excludes request contents, credentials and database errors.

Ten configuration tests and six HTTP tests passed. A repeatable private-network test
started the same binary under two distinct listener/settings roots with spaces/non-ASCII
text, read-only application files and native mounts, and unrelated CWD. It rejected a
writer credential, started/stopped the read-only worker, verified secret-free logs, and
compared selected research-row fingerprints plus the complete public relation inventory.
The temporary database reader/grants were removed afterward. This is partial Q03 evidence,
not independent full native installations or client relocation acceptance. Full `make
check` passed, including 609 Python unit checks. See `docs/server-configuration.md`,
`tools/server_fixture.py` and `artifacts/acceptance/t017.json`.

## T018 authentication boundary tests defined

Nine deterministic tests now specify explicit existing-identity mapping, no first-login
administrator, native identity validity, expiry/revocation boundaries, cookie Origin/CSRF
checks, bearer exemption, current scope/grant checks, hidden-resource non-disclosure,
protected writes and operation-result visibility after revocation. They are registered
as the server `auth` target and included in the integration command. The first run fails
on the absent authentication/authorization modules, as expected before T020–T022. This
is test-first evidence, not authentication acceptance. Provider protocol, persisted
sessions and HTTP cookie transport tests are still required by those implementation tasks.
T019 recovery tests can proceed independently; the authentication dependency chain is
T018 → T020 → T021 → T022.

## T020 authentication providers and native identity lookup

OIDC authorization-code/PKCE uses openidconnect 4.1.0; LDAP credential binding uses
ldap3 0.12.1 with explicit Rustls AWS-LC configuration and normal native certificate
roots. Required provider configuration, exact redirects and subject bindings are loaded
centrally from an explicit file; worker processes omit provider secrets/discovery.
Provider credentials never become native identities or privileges implicitly. Native
lookup reads persons and direct/group-derived scoped grants in read-only transactions;
unknown users and unsupported roles fail explicitly. The verified native project-user
matching policy is `.*`; other Java matching policies are rejected until supported.

Four protocol tests passed against signed local OIDC responses and real OpenLDAP,
covering valid exchanges and rejection of mismatched state/claims/signatures/token
hashes, invalid/empty LDAP credentials and unavailable TLS without plaintext fallback.
Two real PostgreSQL tests matched the seeded administrator and group-based observer
identities; native catalog inventory stayed unchanged. Eleven configuration and six
HTTP tests pass, along with scoped Clippy, architecture and Python lint.
See `artifacts/acceptance/t020.json` and `docs/server-configuration.md`. Enterprise TLS
provisioning is installation-specific; device-code/native file-auth flows remain
unsupported and are not advertised. Persisted sessions/HTTP login remain T022; the
T018 boundary suite is still intentionally red until T021/T022. T019 recovery tests
remain pending on the independent coordination path.

## T021 reusable authorization boundary

Pure domain checks distinguish record read/edit/delete/freeze rights, instance/space/
project scope, shared-record access, metadata administration, protected definitions,
relationship targets/file owners and principal-scoped operation results. Identity expiry
and fresh grants are inputs. Native enum hierarchy and sample authorization annotations
were inspected from the pinned server JAR, and the space observer's shared-record read
was checked through the native API. There is no implicit system-user bypass.

Read checks obtain fresh repeatable-read snapshots. The transaction-boundary adapter
reloads identities and grants in the caller's canonical transaction; coordinator tasks
remain responsible for locking/fencing and invoking it immediately before their decision.
A real PostgreSQL test temporarily removed a group membership inside one transaction,
observed denial, rolled back and verified that the original grants were restored.

Four domain tests, nine authentication boundary tests and three native access tests pass.
Scoped Clippy and architecture checks pass. The small session expiry/CSRF policy module
needed by these tests is present, but T022 persistence, cookies and login routes remain
unimplemented. Evidence: `artifacts/acceptance/t021.json`. Entity-specific lifecycle,
capability and full differential authorization acceptance remains in the later story tasks.


## T022 persisted sessions and HTTP authentication

Implemented all six authentication routes, shared control-database sessions and single-use
OIDC challenges. Session credentials use established random generation and SHA-256 digest
storage; control SQL statement logging is disabled. Browser cookies use the `__Host-`
prefix, Secure/HttpOnly/SameSite=Lax, exact-origin login checks, a separate OIDC browser
binding, and CSRF tokens on mutations. The public contract now states the exact cookie,
completion fields, CSRF response header, and refresh behavior.

Bearer credentials are returned only on new issuance/rotation. Refresh uses an atomic
compare-and-swap and preserves absolute expiry; concurrent refresh has one winner.
Expiry, revocation, provider binding and native identity/access are rechecked across
processes. Cookie/bearer substitution, ambiguous credentials, reused challenges, unsafe
origins and unmapped identities are rejected. Session/challenge capacity is configured
and enforced in the shared store. Migration 0003 revokes early development sessions that
lack the authenticated provider subject; server startup never performs migrations.

Two real control-store tests, three HTTP integration tests (OIDC and actual OpenLDAP),
and four provider protocol tests pass. The HTTP tests use separate API states against
shared PostgreSQL and the native identity directory. They verify logout, refresh,
inspection without existing-token disclosure, CSRF, mapping removal and credential mode
boundaries. The isolated LDAP container publishes no ports and is stopped after testing.
Native and rejection-database schemas remain unchanged. `make check` passes; final scoped
Clippy and control tests also pass after disabling SQL statement logging. Evidence:
`artifacts/acceptance/t022.json`. Recovery/fencing, mutation routes and graphical clients
remain unfinished; session acceptance does not certify native compatibility.


## T019 recovery and fencing scenarios defined

Registered `cargo test -p xtask --test recovery` (also in `make test-integration`) with
nine test groups covering C06–C13, cancellation before/after commit, same-key replay after
response pruning, stale preconditions, principal visibility, all supported publication
readers and live stale database/storage writers. Tests invoke the actual fixture CLI from
an unrelated working directory, select explicit fault points and require a unique bounded
`openmis.recovery-evidence/1` report tied to the pinned release. Their assertions require
two PostgreSQL participants and POSIX storage, measured ordered events, immutable decisions,
state/effect observations and verified denial of old sessions, credentials, role paths,
network access and file descriptors. A boolean success label cannot satisfy the report.

The fixture scenario executors remain deliberately unimplemented until T025/T027/T028.
All nine groups currently fail at that boundary, without skips or fabricated reports;
the six existing CLI tests and scoped Clippy pass. This completes authoring/registration,
not recovery acceptance. The future executor must perform actual fault injection and
participant observations; emitting expected JSON is not an implementation. Diagnostics
are retained in unique temporary directories. Evidence: `artifacts/acceptance/t019.json`.


## T023 durable operation identity and replay receipts

Implemented control-only operation persistence, canonical request digests, principal/key
uniqueness, allocated result references, resource sets, revision-checked state transitions,
shared pending-capacity admission and seven-day response pruning. Concurrent replicas
serialize each idempotency key and resolve replay before fresh preconditions. A changed
intent conflicts; a different principal has a distinct key namespace. Pruned receipts keep
permanent request/target/result identity and never execute fresh admission again. Database
guards reject ordinary tombstone deletion, identity changes, decision reversal and
terminal-state restart. Debug output omits request/result bodies.

Fresh validation is an injected callback; its owning coordinator must retain canonical
locks through prepare. Native allocation, lock acquisition and fresh permission checks
remain adapter/service responsibilities. Commit/abort and terminal transitions require
crate-private decision/publication permits that T024 and later resolution modules will
construct from durable evidence. No public boolean can claim that preparation or
publication succeeded. No native mutation worker or endpoint has been enabled.

Two state/identity unit tests and five real operation-store tests pass, including concurrent
admission, capacity races, stale epochs/revisions, principal separation, recent retention,
pruned replay and immutable tombstones. A separate `operation-store-fixture` control
installation is explicitly enabled only for these store tests; it performs no native
writes and does not establish writer fencing. The original read-only control fixture's
three initialization/rejection tests pass after explicit migration upgrade. Full
`make check` passes. Evidence: `artifacts/acceptance/t023.json`. T019 recovery scenarios
remain expected failures until their real fault executors and coordinator exist.


## T024 PostgreSQL participants and immutable decisions

Implemented complete per-operation participant declarations, cluster-wide prepare capacity
reservations, verified configured database inventories, prepare/resolve drivers and an
ordinary-transaction immutable control decision log. Database roles are explicitly selected,
non-superuser and cannot own schemas or manage roles. Identity checks include cluster system
identifier, database and current/session role. Duplicate database aliases and inconsistent
cluster budgets are rejected. No API or native mutation worker is enabled by these drivers.

A native full transaction ID is persisted before business SQL. Prepared state is observed
independently with matching GID/owner/database/XID; all participants must prepare before
COMMIT. Independent control connections read decisions and intended results without
reexecuting requests. Resolution observes native transaction status, keeps unknown outcomes
unresolved and detects contradictory outcomes. Large response bodies remain prunable;
immutable decisions retain digest and stable identity. Migrations 0005/0006 affect only the
control database; runtime users cannot delete participant evidence or change decisions.

Seven real PostgreSQL integration tests pass against two scratch participant databases,
including concurrent repeated resolution, partial preparation, abort, capacity, identity,
active unprepared transactions and a deliberate external rollback after COMMIT. That
incident's decision and unresolved reservation remain in a separate retained control
database. Four coordination unit tests, five operation regressions, three control upgrade
checks and full `make check` pass. Native/sentinel schemas remain unchanged. Evidence:
`artifacts/acceptance/t024.json`. T025 fencing and later native result/publication checks
remain required; this is not recovery or native compatibility acceptance.


## T025 managed-generation fencing

Implemented separate database, local runtime and durable ownership fencing modules plus
`xtask fence --config <absolute-private-config>`. The installation controller serializes
attempts, blocks writes before physical actions and checks the complete configured resource
set. Only actual driver proofs can advance the recovery epoch; pending operations become
recovering and ordinary write admission remains blocked. Migration 0007 retains immutable
fencing inventories and completed evidence in the separate control database.

The database controller disables retired logins, removes alternate role paths, terminates
sessions, verifies their absence and preserves prepared transactions. Normal participant
connections now reject other login-role membership and ownership of non-public schemas;
both gaps have observed failing regression tests and passing fixes. A separate restricted
recovery identity successfully assumes the NOLOGIN original owner and resolves a recorded
COMMIT without rerunning business updates.

The local Podman profile verifies private namespaces, empty capabilities, no-new-privileges,
read-only root, exact mounts and disabled restart. It terminates the entire private process
namespace and removes its immutable ID. Tests prove that a descendant's open descriptor
cannot resume writing and that the ID cannot restart. Runtime enumeration catches omitted
containers, including stopped ones, and verifies an empty old generation before takeover.
This covers the documented managed-container profile, not arbitrary host writers or remote
supervisors; the initial openBIS handover remains a separate task.

One database test, one storage test and two combined controller tests pass, including the
operator CLI from outside the checkout with file-relative private settings. Missing proofs,
an omitted container and an unavailable participant leave the epoch unchanged and writes
blocked. Seven participant regressions, both three-test control initialization/upgrade
suites, seven CLI checks and full `make check` pass. The controller fixture uses only a
private Unix socket and scratch databases; native/sentinel schemas remain unchanged.
Evidence: `artifacts/acceptance/t025.json`; operating limits and configuration are in
[writer-fencing.md](../../docs/writer-fencing.md). Automatic recovery/publication and the
T019 C06–C13 scenario executors remain unfinished, so no recovery or full compatibility
acceptance is claimed. Interrupted retirement without retained runtime proof stays blocked
for operator investigation.


## T026 durable storage participants

Implemented separate normalized-intent, anchored-filesystem, control-reservation and
journal modules. Explicit roots, owner/group/modes and resource budgets are injected.
Staging is streamed and synchronized outside native roots. Preparation leaves native
paths unchanged; decision replay uses recognizable inode/content versions and atomic
non-overwriting renames, retains before-images and never reverses COMMIT. Partial ABORT
cleanup is idempotent. Unknown/missing objects preserve the decision and remain unresolved.

Migration 0008 records immutable bindings/intents/artifact claims and durable path claims
in the separate control store. Ordered per-path descriptor leases bridge precondition
validation and admission; siblings remain independent. Batch SQL reserves paths without
per-component round trips. Blocking work retains its budget and leases after async caller
cancellation. Path claims remain until coordinated publication; participant resolution
still cannot issue a success/completion permit.

The supported Linux profile requires durable synchronization and same-mount atomic rename.
It rejects path escapes, mutation symlinks, hard-linked files, special files/permission
bits and extended metadata/ACLs rather than discarding unsupported attributes. Native
layout interpretation, public transfers, abandoned-stage expiry and full version retention
remain later adapter/transfer tasks. Worker assembly must validate its complete root
inventory; the fencing controller now verifies all registered directory identities,
non-overlap and actual writable-mount coverage before retirement and before takeover.

Ten real storage tests, two extended fencing/controller tests, five operation regressions,
seven PostgreSQL participant regressions, both three-test control initialization/upgrade
suites and full `make check` pass. Storage tests cover four commit interruption boundaries,
partial abort cleanup, conflicting/sibling path claims, stale owners, missing payloads,
unsafe layouts/metadata, input failures and cancellation during blocking publication.
The fencing tests also verify blocked recovery access is available only after a completed
physical fence; fixture DDL is serialized to avoid concurrent ACL updates.

Evidence: `artifacts/acceptance/t026.json`; operating limits and lifecycle responsibilities:
[storage-participant.md](../../docs/storage-participant.md). Controlled storage interruptions
are not complete process-crash/power-loss acceptance. T027/T028 coordinator/recovery and
reader barriers remain unimplemented; no production mutation routes are enabled.


## T027 durable mutation orchestration and fenced recovery

Implemented complete inventory assembly, native validation locks, intent-before-effects,
resource claims, preparation/decision ordering, mandatory pre-prepare revalidation and
native result verification. Same-key retries return existing operation identities before
fresh preconditions. Decided operations can resume within the current generation without
reexecuting business writes; failed verification retains the decision and recovery state.
Migration 0009 adds coordinated-operation identity and durable resource reservations.

Restart recovery requires completed physical fencing and complete participant inventories.
Restricted recovery identities assume only the original NOLOGIN database owners, verify
cluster/GID/XID identity and reject undeclared prepared transactions. All native resources
must be observed before selecting ABORT for work without a decision. Existing COMMIT is
never reversed. Resolution proofs retain all resource/path claims and cannot expose success;
reader barriers and atomic completion remain T028. Production writes remain disabled.

Four coordinator tests, nine fenced recovery scenarios in one test group, two fencing/CLI
regressions, seven participant regressions, five operation regressions, both three-test
control upgrade suites and full `make check` pass. Tests include two native databases and
storage, seven interruption boundaries, precondition/verification rejection, repeated
resolution, incomplete/overlapping inventories, conflicting resource claims, contradictory
COMMIT evidence and undeclared prepared work. Incident fixtures remain unresolved for
investigation. Database fencing and managed-process retirement are actual; coordinator
interruptions use controlled callbacks. Full actual coordinator-child crashes, publication
consumers and the T019 C06–C13 executors remain required for the foundation acceptance gate.

Evidence: `artifacts/acceptance/t027.json`; API and ownership responsibilities:
[mutation-coordinator.md](../../docs/mutation-coordinator.md). Continue with T028.


## T028 consistent reader permits and atomic publication

Implemented durable per-resource versions and shared query barriers, established in the
same control transaction as accepted mutation intent. Read-only callbacks capture versions
before native access and revalidate them before exposing bounded JSON results. A complete
write during the read still invalidates it. Explicit scopes cover record/history/relationship
and search consumers; unrelated record writes remain concurrent while a shared search waits.
Services must perform nondisclosing access checks before waiting and recheck current native
authorization inside their read callback. Public story handlers remain later tasks.

Read-only file capabilities verify configured root identities, authorize and pin an exact
committed inode under a read permit, then return bounded positional chunks from that same
file. Replacement/unlink cannot switch versions; stale paths, symlinks, in-place changes,
expired streams and exhausted budgets fail explicitly. All roots and concurrency/time/size
budgets are injected; no staging/state writable capability is given to readers.

Migration 0010 adds permanent monotonic versions, immutable operation scopes and durable
barriers, with direct-target backfill for earlier coordinated work. Publication requires
an opaque native-verification proof and current ownership. One transaction verifies all
participant outcomes and claims, checks the intended result digest, advances versions,
releases read/write/path claims and writes the completed/failed receipt. An injected receipt
failure rolls the whole transaction back. A stale-epoch proof is rejected; fenced recovery
can complete publication while ordinary mutation admission stays blocked.

Six publication tests, four coordinator tests, nine fenced recovery scenarios in one group,
ten storage regressions, five operation regressions, both three-test control upgrade suites
and full `make check` pass. Tests cover three partial publication points, all consumer kinds,
pinned old/new streams, read-time version changes, shared search scopes, atomic rollback,
old/new epochs, root/path/version/stream failures and bounded reads. Evidence:
`artifacts/acceptance/t028.json`; protocol details: [publication.md](../../docs/publication.md).
Actual coordinator-child crash executors, full C06–C13 acceptance and native product reader
handlers remain unfinished. Production writes remain disabled. Continue with T029.


## T029 durable job claims and bounded worker dispatch

Implemented separate durable admission requests and accepted-operation links, canonical
principal/key identity, shared pending/running budgets, epoch/attempt leases, monotonic
per-attempt progress, pre-admission rejections and permanent job tombstones. The trusted
worker links a job in the operation intent transaction before business effects. Native
participants, decisions and publication require its current live claim. Terminal job cleanup
uses only immutable operation receipts and never makes a stale claim executable again.
Migration 0011 remains confined to the control database; request bodies are pruned on
job completion/rejection while original identities remain.

Expired claims cannot renew or change owners within a generation. Reclaim requires completed
physical fencing: unaccepted requests return to the blocked admission queue; accepted work
gets recovery claims exposing only its operation ID. A new fence attempt invalidates the
prior completed proof immediately, fixing an observed repeated-generation regression.
Existing COMMIT decisions still complete exactly once; queued requests cannot bypass
ordinary admission while recovery is blocked.

The server worker has registered-kind dispatch, bounded local slots and database I/O,
heartbeat renewal, execution deadlines and graceful shutdown. Interrupted work keeps its
durable claims and reservations for fencing/recovery. Typed configuration and the fixture
example document queue/lease/timing limits; API processes still load no native mutation
credential. The executable currently runs an empty native registry in idle mode until
story-specific compatibility gates pass.

Three queue tests, one actual fenced job recovery test, three worker dispatch tests,
twelve configuration tests, four coordinator regressions, nine fenced recovery scenarios,
two fencing/CLI regressions, six publication regressions, five operation regressions,
both three-test control upgrades and full `make check` pass. The configuration suite
was rerun without integration-only environment variables after its strict unknown-key
check correctly rejected a mixed invocation. No native/reference schema was changed.
Evidence: `artifacts/acceptance/t029.json`; protocol: [jobs.md](../../docs/jobs.md).
Actual coordinator-child crash executors, full C06–C13 acceptance and native service
handlers remain unfinished. Production writes remain disabled. Continue with T030.


## T030 operation inspection and durable cancellation

Implemented authenticated list/get/cancel routes with current principal/administrator scope,
injected canonical target visibility, hidden-target 404s, typed results/errors/pruned
identities, ETags, 202 status locations and non-cacheable responses. Native story visibility
adapters are still unregistered; unknown kinds are hidden. Pagination checks visibility before
exposing continuation, binds opaque expiring cursors to the caller/query, and bounds scan,
row and response work. Current HTTP receipts omit the optional job progress snapshot.

Cancellation registration and the immutable decision writer share the original operation
lock. A registration produces its own control-only receipt, preserves exact retry identity,
and forces the original decision to ABORT. It never claims native cleanup has completed.
The original becomes cancelled only after all participants resolve, verification passes and
publication releases its barriers atomically. COMMIT remains irreversible. Fenced recovery
honors an accepted cancellation with prepared participants but no decision. Migration 0012
changes only control tables; runtime cannot clear the cancellation flag.

Two cancellation store tests, one cursor/access test, four coordinator regressions, three
job regressions, one fenced job recovery and seven publication tests pass; the new publication
group covers four cancellation timing/recovery scenarios against both PostgreSQL participants
and actual files. Four HTTP groups and four provider tests pass in the private native network
with real LDAP and controlled OIDC, including result pruning, access revocation and too-late
cancellation. Main control upgrades (three tests), operation regressions (five tests), full
`make check` and static foundation coverage (11 handlers/case bindings) pass. Initial HTTP
runs exposed incorrect fixture invocation: host-native access timed out, and a container run
lacked LDAP settings. Both were corrected by the complete private-network fixture runner.

Evidence: `artifacts/acceptance/t030.json`; semantics and limits:
[operations.md](../../docs/operations.md). Actual coordinator-child crash acceptance, product
native handlers and full compatibility remain unfinished. Production writes remain disabled.
Continue with T031.


## T031 shared browser UI and relocatable assets

Implemented the Leptos route shell, login/callback, session and capability negotiation,
operation lists/status/cancellation, typed transport and session-generation guards.
Cookie/CSRF authentication stays in the browser transport; future desktop transport uses
the same public interface. Runtime bootstrap changes deployment endpoints without rebuilding
the bundle. The server loads explicitly configured packaged assets through anchored handles,
with bounded sizes, a strict file inventory, CSP, cache policy and no checkout dependency.

The browser transport limits active requests, streamed response size and request duration.
Polling is bounded; uncertain cancellation retains its original identity and never silently
repeats a mutation. Late responses cannot restore a signed-out user's view. Keyboard controls,
focus, live status, 200% zoom and responsive layout are included. Visual inspection exposed
a stale cancellation notice after terminal cleanup; an observed failing regression now passes.

Three transport/state tests, thirteen configuration tests, the asset relocation/bootstrap test,
four actual Chromium browser cases, WASM Clippy/build and full `make check` pass. The burst
case yields between clicks to exercise overlapping fetches; same-tick clicks are coalesced by
the UI. Browser tests use controlled API fixtures under CSP and the actual packaged WASM;
real provider/native HTTP coverage remains separately recorded under T030. CI now checks the
WASM-specific code with Clippy. Evidence: `artifacts/acceptance/t031.json`; interface and build
instructions: [ui.md](../../docs/ui.md). Desktop integration and research screens remain their
later tasks. Production writes remain disabled. Continue with the actual-crash T032 gate.


## T032 foundation acceptance and actual process crashes

Implemented embedded fixture orchestration, bounded private worker configuration and actual
Rust coordinator/storage processes. Every crash case records durable state before SIGKILL;
recovery uses the real installation fencing CLI and measured database/filesystem outcomes.
Twenty-one scenarios in eleven test groups pass, including two crashes between file-renaming
steps, response loss, cancellation, separate-process replay/pruning, current HTTP receipt
visibility, all reader permits, pinned old/new downloads, prepared-capacity rejection,
expired leases with live sessions/descriptors, three incomplete fences and a contradictory
native outcome. Ordered controller events record successful physical proofs before takeover.

The tests found and fixed two product issues: recovery rejected terminal receipts from the
original epoch after a successful fence, and an incomplete fence did not mark pending work
as recovering. Terminal receipts now replay without ownership reassignment; a fence marks
pending lifecycle state while preserving epoch and decision until every proof succeeds.
A report query typo and missing recovery membership for a fixture alias were corrected;
retained incident evidence was not hidden with rollback or cleanup.

The original T019 test combined incomplete physical fencing with native ambiguity discovered
after a successful fence. These are now separate cases: the former cannot transfer ownership;
the latter may have a recovery epoch but must retain COMMIT, barriers and unavailable results.
Declared-participant preservation is compared with the actual checkpoint inventory.

Twenty-one coordination test groups (including nine controlled fenced-recovery scenarios),
four real provider tests, four HTTP groups, three control initialization checks, three native
access tests and two session tests pass. Full `make check`, final scoped Clippy, formatting,
architecture and schema/foundation coverage pass. The unchanged browser package retains its
four passing Chromium cases from T031. The recovery matrix runs from unrelated directories
with spaces/Unicode; control and native schemas remain isolated. New regression fixtures use
a fresh cluster because failed-fence/contradiction cases deliberately retain prepared work.

Evidence: `artifacts/acceptance/foundation.json` (21 copied case reports and source/log hashes)
and `artifacts/acceptance/t032.json`. Setup and scope: [recovery-fixtures.md](../../docs/recovery-fixtures.md).
Q01/Q02/Q05/Q06/Q07/Q08 pass only their applicable foundation subsets; full deployment,
SDK/desktop relocation and BAM tooling checks remain their owning tasks/T149. No production
worker topology, native record mutation compatibility or hardware power-loss certification
is claimed. Production write admission remains disabled. Continue with T033–T035 tests.

## T033–T035 completed US1 test definitions

Eight registered `native-compatibility` test groups define 29 native scenarios for
C01–C04 and C14–C16: independent native observations, unchanged research/schema/file
inventories, scoped access and revocation, unsupported profiles, both handover
directions with residual sessions and external mutators, interrupted/reversed
transitions, native record mutations and a repeated bidirectional cycle.

The test binary compiles; all eight groups currently fail explicitly because the
US1 executors are unimplemented. This is the intended test-first state, not passing
compatibility evidence. The existing eight CLI tests still pass. T036–T054 must
implement the adapters, transitions and actual measurement executors before these
cases can pass or a native capability can be advertised. Evidence:
`artifacts/acceptance/t033-t035.json`.

## T036 completed organizational mapping

Pure domain space/project types and schema-213 readers preserve public native IDs,
scoped project codes, internal keys for authorization, nullable descriptions and
modifiers, microsecond attribution, freeze flags and native ownership. Bounded
keyset readers use bound IDs and caller-owned snapshots. Row revisions include
native fields and tuple identity with timezone-independent timestamp inputs.

Two real PostgreSQL integration groups pass, covering the independently queried
native rows, paging, missing/injection-shaped IDs, null/empty/Unicode descriptions,
project moves, revision changes and rollback preservation. Scoped Clippy and
architecture checks pass. These are low-level mappings; authorization/publication
composition and full resource revisions remain T041. No new public capability or
production write admission is enabled. Evidence: `artifacts/acceptance/t036.json`.

## T037 completed research/value mapping

Object and collection readers preserve permanent IDs, shared/space/project/collection
placement, component containers, custom types, native deletion/freeze state, metadata
and attribution. Shared property mapping distinguishes ordered arrays from native
unordered multi-reference/vocabulary membership and preserves exact integer, real
and JSON text. Absent properties, empty strings/arrays and JSON null remain distinct.
Unknown value kinds or unrepresentable array elements fail explicitly.

Three real native test groups pass, including comparison with the frozen native API
seed observations, scoped placement, timezone-stable reads/revisions, and transactional
empty/null/omission changes followed by rollback. Scoped Clippy passes. The mapper
requires a caller-owned stable snapshot; resource authorization, complete revision
composition and public endpoints remain later tasks. Evidence: `artifacts/acceptance/t037.json`.

## T038 completed dataset metadata mapping

Dataset mapping preserves object/collection ownership, native validity, attribution,
type/properties, DSS/AFS identity, physical locations, linked content copies and
container kind. Physical archive states follow the bundled Java enum; completeness
follows the native T/F/U domain constraint. External addresses and native locations
are retained verbatim without resolving or fetching them. Datastore session tokens
are not selected. Metadata availability never substitutes for a verified file read.

Two real PostgreSQL groups pass for physical/link/container/AFS rows, independent
native seed observations, scoped ownership, timezone invariance, six archive
statuses, three completeness states and native rejection of an unknown status.
Transactional probes roll back. Scoped Clippy passes. Storage access and lifecycle
mutation semantics remain T044/T046. Evidence: `artifacts/acceptance/t038.json`.

## T039 completed native metadata definitions

Typed metadata readers preserve entity types, property definitions/assignments,
semantic annotations, type groups, vocabulary/term labels, official status, ordinals
and source URIs. Native groups and value inheritance are not relabeled as provider
ancestry. Provider-specific units/ancestry remain preserved in native metadata and
are interpreted by the later catalog importer. Required behavior includes native
generation, uniqueness, references, patterns, schema/transformation rules and exact
script source identities. Reading source never executes or approves it.

Three real native definition groups pass against the frozen catalog and live
vocabulary/annotation observations. A regression exposed script-availability changes
missing from type revisions; full native behavior revisions now cover them. Four
research groups also pass, including internal vocabulary namespace consistency.
Scoped Clippy and architecture checks pass. Full `make check` passed for T036–T038
before these definition changes. T040 must verify equivalents and block unknown
required behavior. Evidence: `artifacts/acceptance/t039.json`.

## T040 completed native validation

The pure domain validator enforces complete-record required/type/multiplicity and
protected-definition rules. The versioned adapter reloads native definitions and
current access, normalizes values, checks reference types/deletion/visibility,
vocabulary membership and assignment-level uniqueness. A reference denial checks
only identity/scope/type/lifecycle; malformed unrelated target properties cannot
produce a different error. Candidate code generation matches the measured native
continuous-prefix mode; actual serialized allocation remains T042.

Seven behavior groups pass against the actual fixture. Normalization matches 77
native API probes and 1,000 additional measured Java binary64 cases. The native
API probes and automatic-code probe removed their temporary records and preserved
the existing object inventory; native audit/session/allocation state advanced.
The contract now represents NaN/infinities and null array members explicitly.
Integer and JSON precision remains intact. Empty-versus-unset writes and unsupported
required scripts, schemas, transformations, patterns, inheritance or ancestry fail
explicitly. Existing empty values remain readable.

`make check` passed, including 619 Python tests and the Rust foundation checks.
The final reference error-ordering regression passes with the seven native groups,
and scoped Clippy passes. Five native research-value groups also pass. Evidence:
`artifacts/acceptance/t040.json`; behavior boundaries and reproduction instructions:
[Native validation](../../docs/native-validation.md). Production writes remain disabled.
T041 canonical authorized/publication-aware reads and T042 mutations are unfinished.

## T041 completed canonical reads

The shared reader supports authorized detail and bounded native-key browsing for
spaces, projects, collections, objects and datasets. It preserves the typed native
values and lifecycle/storage distinctions from T036–T039. It reloads grants, checks
all exposed reference targets and does not enter a publication wait for missing or
denied records. Protected re-selection rejects changes between admission and read;
the visible lookahead record and its references are included in publication scopes.

The coordination crate implements the adapter's injected `ReadBarrier` with actual
control-store snapshots, concurrency permits, deadlines and final epoch/version
checks. Query cursors bind the principal, kind and query/access/definition versions
without depending on individual page members. Record revisions also include effective
definitions and publication versions. Native record/property/storage/definition
transfer sizes are bounded before materialization. Transport serialization has a
separate byte budget in the later HTTP handlers.

Four native reader groups and one actual publication/reader integration group pass.
The latter covers ownership rejection, concurrency capacity, changed versions and
epochs, actual two-page native browsing and stale cursors. It creates fresh control-only
databases in the existing isolated control cluster; native schema remains unchanged.
`make check` passed with 619 Python tests and the Rust foundation checks; scoped
Clippy passed. Evidence: `artifacts/acceptance/t041.json`; design and reproduction:
[Canonical reads](../../docs/canonical-reads.md).

T042 native allocation/mutations, T049 public endpoints/cursor encoding and the
later search/filter/sort story remain unfinished. Production writes remain disabled.

## T042 completed core native record mutations

The versioned adapter now allocates native IDs, creates spaces, projects,
collections, objects/components and container datasets, and updates descriptions,
properties and metadata. It executes through actual coordinator participants,
retains native access/model/reference/record locks, checks public revisions and
rechecks current permissions and constraints before preparation. It preserves
native attribution, exact JSON/numeric/array values, property-row identities,
measured version increments, generated codes and parent timestamps. Missing native
configuration or unsupported behavior produces a rejection instead of a guessed
rule. Runtime settings and connections are injected; deployment paths are not
embedded in the adapter.

Explicit movement commands cover projects between spaces, collections between
projects, object placement and dataset owners. They include implicit descendants
and old/new parents in locks and publication scopes, and preserve native no-op
behavior. Project moves also reserve the global access scope. Combined placement
and metadata edits increment the root version once. Nested and cross-scope
components use their immediate container code and start at native version 1;
moving a container leaves its components in place. Project relocation changes
contained objects' identifiers/versions while retaining their modification time
and actor. The corresponding native probes were removed and existing research
records preserved; archived sources and observation digests retain provenance.

Integration on private copies verifies actual prepare/commit/abort, unpublished
reads, replay, stale revisions, identity expiry, changed model/owner state,
uniqueness, freezing, hidden locks and savepoint invalidation. It also checks
independent updates in the same project, all three native property tables and
placement/containment/project movements. Corrections made during this task include
consistent list/detail revisions and receipt validation before PREPARE. The earlier
malformed-receipt fixture incident was durably aborted; its evidence is retained.

Five allocation groups, four operation/code groups, two pure property-row groups,
three property-storage integration groups, four database/filesystem coordinator
regressions and the expanded native mutation integration pass. Full `make check`
passes with 619 Python tests plus the Rust checks. The final movement and quality
logs are `.cache/logs/t042-project-movement-complete.log` and
`.cache/logs/t042-project-full-check-fixed.log`.

This completes the core mutation primitive task, not the US1 round trip gate.
Relations, lifecycle, history and public dispatch remain T043–T045/T049. Linked and
physical registration require storage/transfer integration in T046/T102. Large
moves beyond the bounded related-record budget and unverified/protected states
are rejected explicitly. Production writes remain disabled and full compatibility
is not certified. Evidence: `artifacts/acceptance/t042.json`; reproduction and native
rules: [Native mutations](../../docs/native-mutations.md).

## T043 complete: semantic references and provenance

Native relation identities, authorized direction/kind-filtered listing and detail,
locked-revision removal and coordinated creation are implemented. Property-backed
semantic references remain separate from object/object and dataset/dataset
parent–child provenance. Semantic edits preserve unrelated members and use the
existing complete-property validation and native row allocation/reuse rules.

The native API probe recorded 18 observations, including four cycle/self-link
rejections, then removed its temporary records while preserving existing research
records and relations. Its archived source and observations are linked from
`fixtures/manifests/native-relations.json`. Sample relations use sequence IDs;
dataset relations use their real composite keys. Provenance edits update both
endpoints' modification attribution without incrementing their native versions.
Native freeze flags, protected types and reference cardinality remain enforced.

Reads repeat selection under publication permits, protect pagination lookahead,
and reject stale principal/root/filter-bound cursors. Revisions are consistent
between lists/details and across session timezones. Graph mutations retain a
nonblocking table lock through the coordinator decision and recheck bounded
reachability before prepare, preventing concurrent cycle creation. Identity,
permission, model and native-state checks also run before prepare.

Three pure rule/identity groups and three actual native read groups pass. The
expanded copied-native coordinator group passes creation/removal, preservation,
cycles, freeze and contention checks, publication, replay, stale revisions,
recreated dataset edge preconditions and expiry-induced abort. No prepared native
work remains after the group. Full `make check` passes, including 619 Python tests;
five external integration tests are excluded from that command and the relevant
native suites were run separately. The test orchestration now boxes its large
phase futures after the expanded combined test exposed an async stack overflow.

The committed semantic scenarios cover object references; T042 separately checks
all three owner property-table mappings. Graph mutations serialize per native
relationship table and reject work exceeding 65,536 reachable nodes or the
participant deadline. Native history, lifecycle, handover and public dispatch
remain later tasks. Production writes remain disabled and full compatibility is
not certified. Evidence: `artifacts/acceptance/t043.json`; rules and reproduction:
[Native relations](../../docs/native-relations.md).

## T044 complete: native lifecycle

Deletion and restoration now run through retained native locks and actual
coordinator participants. Research records use native deletion batches, original
root markers, owner/component cascades and attribution. Earlier independent
batches survive restoration. Empty spaces/projects are permanently deleted with
the native grant and foreign-key effects. Frozen/protected records, nonempty
organization targets, unsupported nested sample cascades and unavailable physical
archiver transitions are rejected before writing. Container archive/unarchive
remain verified native no-ops; physical and linked storage references are preserved.

The native probe recorded 38 outcomes, including nine rejections, and removed its
temporary hierarchy while preserving existing records and uploaded bytes. Tests
cover the supplied-versus-untouched distinction for references to trashed objects,
stale plans, savepoint rollback, actor expiry, replay, independent batches,
pre-publication reads and deletion of the actor's own scoped space. No prepared
native transactions remain after the coordinator group. Bounded SQL selections
check byte sizes before transferring native state. The probe resolves its DSS
endpoint from the registered datastore rather than embedding a host or port.

T044 supersedes T041's negative-read behavior: missing and hidden record IDs now
share a class-wide publication boundary so permanent deletion cannot expose an
unpublished 404. Unknown or ineligible principals are still rejected first.

Full `make check` passes, including 627 Python tests and the Rust quality/unit
checks. Relevant copied-native lifecycle, reference, read and coordinator suites
were run separately and pass. Evidence: `artifacts/acceptance/t044.json`; native
rules, explicit exclusions and reproduction: [Native lifecycle](../../docs/native-lifecycle.md).
History appending, storage integration and public dispatch remain T045/T046/T049.
Production writes remain disabled and full compatibility is not certified.

## T045 complete: native history and transaction attribution

Authorized history reads now preserve native property and relationship intervals,
content-copy history, source identities, exact values, nullable authors and current
property projections. Revision-bound pagination, publication checks, reference
redaction, row/byte bounds and timezone normalization protect those reads.

The native PostgreSQL rules append history in the same transaction as record edits.
OpenMIS verifies all 53 measured history rules before mutation validation and
preparation and does not add duplicate entries. The independent probe recorded 23
snapshots and removed its temporary records. It confirms no-op behavior, lexical
JSON changes, array/reference changes and the native retention of an existing
property's original author when another actor edits it.

Five native read groups pass, including exact comparison with the independent API
property history. The actual coordinator suite verifies one append for a changed
property, unchanged prior history, no extra append on replay/equal/stale requests,
blocked reads before publication, and complete history rollback after expiry or
changed-definition rejection. No prepared native transactions remain. Full
`make check` passes, including 627 Python tests and the Rust quality/unit checks.
Evidence: `artifacts/acceptance/t045.json`; representation and reproduction:
[Native history](../../docs/native-history.md).

History routes and their nullable-author wire mapping remain T049; history UI is
T113. Storage and full installation assessment remain T046/T047. Production writes
and full compatibility certification remain disabled.

## T046 complete: native storage and notifications

Explicit store/share bindings now resolve native UUIDs and stored relative locations
onto verified committed-root capabilities. Authorized DSS/AFS listings and downloads
use bounded descriptor-anchored filesystem access, native metadata/index rechecks,
publication barriers, revision-bound cursors and pinned inodes. Native private `.afs`
metadata is excluded while snapshots and trash retain their native visibility.
External, archive and pending references remain represented without false download
success. Path-info and message catalogs verify their database/cluster identities.

Dataset creation now coordinates the native creation notification with the main
record. Actual prepare/decision tests prove one message on commit/replay, no message
on abort, and no remaining native prepared transactions. The native message's Java
list encoding and process identity are preserved. Public dispatch must include
both participants.

Three layout groups, three auxiliary-catalog groups, filesystem safety tests and
a copied-native reader group pass. Four committed files match the frozen native
inventory; DSS/AFS listings match the independent API oracle. Tests also cover
authorization, stale/foreign cursors, hidden metadata, archive/pending references,
publication failure and replacement during a pinned download. Full `make check`
passes, including 627 Python tests. Evidence: `artifacts/acceptance/t046.json`;
[Native storage](../../docs/native-storage.md) describes scope and reproduction.

Complete assessment and actual Java mutator exclusion remain T047/T048; file
routes are T052. Production writes and full compatibility remain disabled.

## T047 complete: compatibility assessment

Manifest-based assessment now checks artifact/runtime/source provenance, adapter and
schema revisions, native database identities, nineteen catalog categories, required
services/behavior, residual materials and registered storage/share bindings. It
distinguishes incompatibility from missing evidence and provides specific remediation
without migrating or normalizing the installation. Unknown source commits remain
null; only contradictory verified source/build associations are rejected.

The bounded read-only catalog reader matches the original frozen installation and
preserves native sequence positions and prepared work. Generated internal trigger
numeric names are separated from behavior. Fifteen changed domain CHECK cast
expressions in the restored mutation-test copy remain an explicit structural
discrepancy requiring a separate profile. Native definitions are inspected for
required scripts, schemas/transformations, patterns, inheritance, generation and
multiplicity without executing arbitrary code. All registered stores must be bound.

Seven policy groups, five live catalog groups and four fixture-tool tests pass.
Full `make check` passes, including 631 Python tests. The candidate artifact/runtime
and storage observations are verified, but production acceptance receipts are absent:
its report remains incomplete with no certified capabilities. Synthetic positive
unit-test receipts are never published as release evidence.

Evidence: `artifacts/acceptance/t047.json`;
[Compatibility assessment](../../docs/compatibility-assessment.md) describes the
trust boundary, exclusions and reproduction. Verified handover is T048 and public
assessment routes are T051. Production writes remain disabled.


## T048 complete: persistent verified handover

The control store separates admission from existing ownership so accepted jobs can
finish while fresh requests are refused. Durable handovers preserve retry identities,
revision checks, operator notes, blocked attempts and verified reversals. Public
notes never satisfy a physical check. A local controller serializes against recovery,
retires complete isolated generations, fences SQL roles/sessions and rechecks every
configured participant before advancing the ownership epoch. Unknown mutation roles
and overlapping writable containers, including stopped containers, block transfer.

Settlement preserves prepared transactions, lagging consumers, native journals,
queues and file transfers. Completed OpenMIS journal receipts and before-images are
verified against immutable intents and decisions. Native QueuePersister inspection
uses the pinned header offsets: consumed command records can remain in an empty queue.
It neither deserializes commands nor deletes evidence. Fresh catalog assessment and
physical rechecks precede activation; entering or leaving a legacy turn invalidates
derived search state and advances publication versions atomically with ownership.

Three durable-state groups, three native-queue groups, five coordinator groups,
a physical interruption/reversal/bidirectional scenario, two existing fencing
controller regressions and three control-store checks pass. The physical scenario
also exercises the private operator CLI outside the checkout. The control fixture
is upgraded to schema 13. Full `make check` passes, including 631 Python tests.
Known read-only prepared transactions and a descriptor probe from interrupted test
runs were cleaned up without touching the native reference or prior recovery incidents.

Evidence: `artifacts/acceptance/t048.json`; [Handover](../../docs/handover.md) documents
configuration, trust boundaries and reproduction. Positive component receipts are
synthetic and confined to disposable fixtures. Actual Java-service roundtrip/C14/C15
story acceptance remains T054; public routes and screens remain T051/T053. The
candidate release profile does not certify production writes or full compatibility.


## T049 — native record, relation and history API

Completed the eleven entity/relation/history routes with authenticated native
reads, lossless property/history representation, strong ETags, bounded opaque
cross-replica cursors and explicit unsupported-query errors. Public mutations
validate transport/conditional identity and persist a typed queued operation.
Queued and admitted receipts share a stable tracking ID; cancellation, retries
and pruning retain their durable identity and current authorization checks.

The native worker decodes current native definitions and runs the existing
organization/research/relation/lifecycle writers through the coordinator. Dataset
creation includes the native message participant. Typed results are constructed
from the retained native transaction, verified after commit, and published only
when all participants resolve. Normal-generation result revisions match subsequent
GETs. Recovery retains original receipts and checks native contents without
reexecuting business SQL. Historical receipt revisions can become stale.

Control migrations 14–16 add shared read cursors, queued receipt scope and immutable
native receipt authorization evidence. Pending status is visible through a
Boolean-only authorization path which cannot expose unpublished records. Deleted
spaces/projects retain their scope; trashed records and removed-relation endpoints
receive fresh visibility checks. HTTP retry lookup precedes native target reads,
including after the target disappears.

Validation: full `make check` passed (636 Python tests, five integration tests
intentionally deselected there); all five authenticated HTTP groups passed; the
native dispatcher scenario passed across all five record kinds, relations,
notifications, lifecycle, replay, locked preconditions and receipt visibility.
Four job groups, the cursor group, the native organization/research/lifecycle
regression and all five coordinator groups passed. The lifecycle regression
harness now handles bounded pre-admission NOWAIT contention; its interrupted
fixture was restored through the actual worker and recorded separately.

See [native-record-api.md](../../docs/native-record-api.md),
[t049.json](../../artifacts/acceptance/t049.json), and
[t049-test-cleanup.json](../../artifacts/acceptance/t049-test-cleanup.json).
Default executable writes remain gated. Unsupported rename, restore relocation,
physical archive, non-container dataset creation and query options remain explicit
exclusions to evaluate in T054. This is component evidence, not full compatibility.
T050 metadata-definition routes are next.

## T050 completed native definition routes

Seven authenticated read-only routes expose native entity types, property definitions,
vocabularies and terms. They preserve native ordering, required/editable flags, exact
metadata and behavior descriptors, while withholding internal definitions and executable
script bodies. All reads use current native permissions, publication barriers, bounded
materialization and durable cursors bound to the principal, query and revision.

Six actual authenticated HTTP groups pass, including cross-replica paging, hidden and
missing definitions, invalid requests, stale cursors and unsettled publication. Native
assignment expectations come from independent database reads. `make check` passed with
641 Python tests (five integration tests deselected) plus the Rust, UI, lint, formatting
and type checks. [Native definitions](../../docs/native-definitions.md) documents the
behavior; `artifacts/acceptance/t050.json` records evidence. Production writes remain
disabled, and this result does not certify complete native compatibility.

## T051 completed public compatibility management

Five administrator-only routes expose immutable assessments and the existing durable
handover controller's state. Public handover actions and their operation receipts
commit atomically in the control database. Replays work during a legacy turn and
before stale preconditions or unavailable collectors are consulted. Evidence remains
unverified notes; advance only requests local operator work, and abort keeps admission
closed. Epoch-zero assessment receipts cannot acquire native participants. Public
handover creation requires local initial-generation enrollment.

Eight actual authenticated HTTP groups pass, including three fresh native catalog
reads, missing acceptance/storage evidence, replica replay, stale revisions, access
barriers, rollback and immutable control identities. Non-SQL observations are fixture
inputs; they do not certify host collection or a Java handover. Control (three groups),
handover (three) and native dispatch (one) regressions pass. `make check` passes with
641 Python tests, five integration tests deselected, and all Rust/UI/static checks.
[Management API](../../docs/management-api.md) documents collector assembly and the
explicit default exclusion: assessment creation is not advertised without a registered
local collector. `artifacts/acceptance/t051.json` records evidence. Native writes remain
disabled in the default executable; full compatibility remains uncertified.

## T052 completed existing dataset-file HTTP reads

Two authorized routes expose the native bounded file inventory and pinned byte streams.
Opaque file references retain full Unicode logical paths across replicas. Pages expose
native directory flags, nullable unknown sizes and explicit dataset storage availability;
private physical roots and AFS metadata remain hidden. Downloads support single ranges,
strong conditional range checks and verified whole-file hashes. Session/native access
and publication checks repeat between chunks. Stream slots last until body completion
or drop; replacement preserves the pinned inode, while in-place changes fail the stream.

Ten actual authenticated HTTP groups pass, including the copied DSS/AFS bytes, exact
ranges/hashes, long filenames, empty files, cross-replica cursors, stream capacity,
replacement, in-place changes and session revocation. Both existing native-file regression
groups pass. `make check` passes with 645 Python tests (five integration tests deselected)
and all Rust/UI/static checks. The new storage DTO was added to the typed-roundtrip
registry after its missing registration was detected. Evidence is in
`artifacts/acceptance/t052.json`; [file API behavior](../../docs/dataset-file-api.md)
documents deployment assembly and remaining throughput qualification. Default executable
capabilities include these routes only when explicit verified storage services are attached.
Full native interoperability and write admission remain subject to later acceptance.

## T053 completed compatibility and handover guidance

The shared WASM UI now displays registered local assessment profiles, actual findings,
remediation and certified capabilities. Handover views show recorded checks, blockers,
operator steps and verified transition state. Completed management requests do not imply
writer activation. Notes cannot satisfy verification checks; abort keeps writes closed.
Uncertain replies retain the exact idempotency key, revision and payload for explicit
retry, while known rejections preserve form text. Session guards discard late replies.

Eight actual Chromium browser groups pass, covering the four existing foundation cases
and four management cases, including keyboard navigation and 200% zoom. WASM Clippy,
native UI tests and full `make check` pass (647 Python cases, 9 integration cases
deselected). Captured incomplete/blocked/active screens were inspected. Browser replies
are controlled API fixtures, not a native compatibility claim. See
[UI documentation](../../docs/ui.md) and `artifacts/acceptance/t053.json`. T054 still
requires actual native roundtrip acceptance before advertising the US1 core slice.

## T054 partial implementation and native history fix

A physical PostgreSQL copy preserves the pinned catalog. Actual Rust read services
match 21 native records, 56 history intervals, definitions, relationships and four
dataset files. Read-only preservation checks cover 68 native tables and 60 sequences.
Actual Rust mutations created seven records across all five kinds, updated values,
linked/unlinked, trashed/restored and replayed an acknowledged request without duplication.
Seven denied operations preserved their observed state. The controller removed the Rust
workers and fenced their role in all three native databases; the held-descriptor probe
could no longer write. Java then read all 28 records with matching properties, attribution,
relations and history.

The next native edit exposed an upstream `NullPointerException` when a nullable string
array enters history. A separate Java-only create/update/read sequence reproduces the
failure, while the Java current-property read succeeds. Rust reads the native edits and
all 104 intervals, but the required native history comparison cannot complete. The
[diagnostic](../../docs/openbis-7.0.0-null-array-history.md) links the executed probe,
native replies, database history rows and pinned server bytecode. Requirements and the
reference artifact remain unchanged; T054 is unchecked and later phases have not begun.

Explicit core-record qualification scope now prevents a partial profile from standing
in for full C01–C16 certification. It still requires all seven scoped acceptance receipts;
none has been issued. Durable activation checks retain scope and certified capabilities.
The public story runner, remaining authorization/unsupported and handover cases, and
repeated full cycles remain unfinished. The fixture's controlled generation setup does
not claim a successful product-controller activation. `artifacts/acceptance/us1.json`
records the blocked state and evidence, not a pass.

The implementation turn's `make check` passed: all registered Rust/static checks and 656 Python tests, with
nine integration tests deselected. The actual physical-handover regression also passed,
including the new durable scope assertions. This validation does not replace the blocked
US1 native interoperability gate.

The user subsequently authorized fixing openBIS itself. The local patch replaces one
private array-conversion method, retaining null elements and the original non-null
converters. Its JAR is reproducible and has a distinct recorded SHA-256. It is installed
in both AS/DSS library copies of the cycle fixture; original artifacts and the original
reference instance are preserved. Installation preserved schemas, stored history and
dataset bytes. All 18 public-binding regression checks and native API probes for string,
integer, real and timestamp arrays pass. The previously failing object history matches
Rust, and a complete native capture succeeds.

The explicit patched candidate retains empty acceptance receipts. At the end of the
patch-only turn, differential history still differed on ten relationships referencing
purged probe objects; the subsequent T054 work below resolves that presentation difference.
The remaining public scenario executors, full case matrices and repeated cycles remain
unfinished. T054 stays unchecked. See the
[patch manifest](../../fixtures/manifests/openbis-7.0.0-null-array-history.json) and
[resolution](../../docs/openbis-7.0.0-null-array-history.md).

Post-patch `make check` passed with 657 Python tests and all registered Rust/static
checks, including nine assessment groups. Native workers are healthy and no prepared
native transactions remain. Verification is recorded in
`artifacts/acceptance/openbis-null-array-history-patch.json`; this receipt certifies the
specific local bug fix, not completion of T054 or full compatibility.

## T054 public read-only and nullable-array scenarios

The public C01 runner now compares fresh native API observations with the actual Rust
read services and production catalog collector. It verifies the installed AS/DSS
patched JAR copies, DSS/AFS artifacts, running image identities and worker start times.
All five record kinds, definitions, properties, placements, relationships, history,
file content and availability match. The Rust read/assessment window preserves native
tables, sequences, history, committed files and all three schemas. The binary embeds
its helpers and selected candidate and runs from an unrelated working directory.

The additional `nullable-array-history` public roundtrip case passes for string,
integer, real and timestamp arrays containing null elements, comparing initial/current
values and closed/live history after native updates. Native APIs remove the probe
objects. The read-only command rejects this mutating scenario. These are case passes,
not qualification of all US1 operations.

Collection intervals referring to purged samples remain visible in OpenMIS. Their
absence from the native API is accepted only when exact independent SQL evidence
accounts for every retained interval, including author and microsecond timestamps.
Regression tests reject missing, duplicate and altered intervals. JSON comparison
evidence also retains exact numeric precision while remaining serializable.

The compiled adapter revision is recorded instead of inferred from a mutable source
checkout. The candidate now names the current adapter revision and still has no
acceptance receipts. C01 requires a matching candidate whose only incomplete issues
are the outstanding acceptance evidence; it does not manufacture its own qualification.
Fixture readers now receive the inspected project-authorization switch explicitly.
Unqualified per-user patterns and disabled authorization enforcement fail before
the scenario runs.

The full US1 suite reports **2 passed / 7 failed**. The unfinished public authorization,
unsupported-profile, mutation, repeated-roundtrip and handover executors account for
the failures. The non-parallel T054 gate remains unmet, so T055 and later phases have
not begun. The regular local check suite passes; that does not replace this story gate.
The final local check includes **687 passing Python tests** (nine integration tests
deselected) and the registered Rust/static checks. Both implemented native scenarios
were rerun successfully after the final changes. Native workers are healthy, only
the legacy generation retains application login privileges, and no native prepared
transactions remain. The measured summary is in
`artifacts/acceptance/t054-public-verified/summary.json`.
Commands and precise evidence scope are documented in
[native compatibility scenarios](../../docs/native-compatibility-scenarios.md).

## T054 completed native core-record qualification

The incomplete status above is historical. The missing public scenario executors
are now implemented. One complete run passed **9 story groups / 30 native cases**,
with zero failures, ignored tests or filtered tests. It ran against a fresh physical
copy of the seeded native installation, with the exact patched AS/DSS libraries,
pinned runtimes and one compiled worker throughout. The original upstream fixture
and release tarball remain intact. Evidence is archived under
`artifacts/acceptance/t054-final/`; its inventories retain the original case reports,
before/after measurements, helper sources and file digests.

The passing run covers all five record kinds, definitions, values, relations,
history, existing file content/availability, all four nullable-array kinds, durable
mutations, denied operations and idempotent retry. Two complete Java → Rust → Java →
Rust cycles observe native edits and preserve untouched research state. Authorization
covers instance/space/project/shared access, revocation, disabled identities,
inaccessible reference properties, protected metadata and rejected record writes.
Eight unsupported-installation cases reject admission without migrating the source.

Handover evidence includes both directions, eight interruption/reversal cases and
seven unresolved-work/fence failures. Real processes exercise retained SQL sessions,
held file descriptors, schedules, dropboxes and external ingestion. Pending journals,
messages, transfers and prepared transactions remain intact when activation blocks.
The fixture setup exposes unqualified transitions only through an explicit fixture
path; its reports carry no certified capabilities, and the ordinary path rejects
the empty candidate. Separate fault evidence proves mismatched artifacts still block
that fixture path.

Native comparisons exposed and fixed three implementation issues: project-visible
records must redact inaccessible property references; managed entity types remain
readable under native policy while their write protection remains enforced; and
sequence privilege checks must guard non-sequence relations with a SQL `CASE`.
The fixture launcher also archives stale PID files only after verifying that the
retired container is absent. Fresh setup now provisions restricted readers, explicit
control/generation bindings and native XML/nullable-array values. Preparation was
repeated under a different root and container mount containing spaces and Unicode.
Runtime handover tests execute serially so unrelated container changes cannot invalidate
the complete mutator inventory.

The seven actual US1 receipts produce a separate
[core-record profile](../../artifacts/acceptance/t054-final/core-records-profile.json).
The embedded candidate retains empty acceptance receipts. A subsequent run with the
exact archived worker passed the **ordinary controller activation path in both
directions**, with `candidate_fixture: false`, compatible assessment and only
`native.records` certified. See the
[qualified handover evidence](../../artifacts/acceptance/t054-qualified-handover/summary.json).
No fabricated receipt or fixture exception supplies this qualification.

Final `make check` passed: formatting, lint, type/architecture checks, **108 Rust tests**
and **701 Python tests**. Nine Python integration tests are excluded from that unit
command; the separate native story suite above supplies T054's integration gate.
Both modified fixtures finish with healthy AS/DSS/AFS workers, exactly one active
legacy application login role, no active Rust application role and no prepared
transactions. The fresh fixture is at legacy generation 48; the development fixture
is at legacy generation 55.

[us1.json](../../artifacts/acceptance/us1.json) records the current result and its
scope. T054 is checked, bringing completion to **54/150**. Metadata mutations,
governance/processes, file writes, complete clients/SDKs, production server dispatch
and full product qualification remain later tasks. Earlier failed/partial evidence
is preserved under `artifacts/acceptance/t054-resume-original/` and its original
execution directories. No checklist review markers or extension hooks were changed.
