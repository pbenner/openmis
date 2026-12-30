# Durable transfer sessions

T100 provides manifest rules, control persistence and an application admission service.
T101 adds bounded chunk streaming and complete-file verification in private staging.
T102 includes physical-dataset and mutable-file upload/replacement finalizers,
read-only native admission, and durable worker dispatch. Both finalizers coordinate
native metadata, auxiliary databases, storage and control-only publication records.
T103 adds cancellation, expiry, resumable status and fenced staging cleanup.
HTTP integration follows in T104–T105. Native integration tests exercise
current permissions, lifecycle rules, workflow requirements and all participants.
No public transfer endpoint is assembled yet.

`domain::transfer::Manifest` fixes the global chunk map in submitted file order.
Each file has a contiguous range of 8 MiB chunks; its final chunk may be shorter.
Empty files have zero chunks. The map uses one record per file and computes a chunk
on demand, including for lengths above JavaScript's exact integer range. Checked
arithmetic and injected file/count/manifest limits bound work before any staging.
Paths are relative, preserve Unicode exactly and reject traversal, empty components,
backslashes, drive prefixes, duplicate names and file/directory prefix conflicts.
Unsupported link objects are rejected by the strict public input contract.

`TransferServices` receives the control connection, current generation, concurrency,
deadline, admission quota, lifetime and manifest budgets explicitly. Its `TransferAccess`
port resolves canonical owners and configured storage resources, including replacement
IDs and parent IDs. Dataset admission must validate the exact process context through
the guided workflow service. This port grants no publication capability: rights,
lifecycle, native definitions and guided requirements must be checked again at finalization.
No runtime routes assemble this service yet.

Migration 0031 stores the principal-scoped idempotency key, exact typed request,
manifest, owner, storage resource, opaque staging key, manifest revision and expiry.
A retry returns the original identity and expiry. Changed target, file order, names,
sizes or process context conflict. File descriptions and snapshot labels remain in
the separate file-extension tables, as selected by the user. No native dataset or
process submission is created during transfer admission.

Private chunk receipts record accepted index, SHA-256, staging token and receipt time.
The byte service must verify length/hash and durably synchronize bytes **before**
recording one. This control method does not pretend to hash supplied content.
Concurrent identical retries retain one receipt; a conflicting hash cannot overwrite it.
Progress and bounded, index-ordered pages survive a new control connection. The immutable
manifest derives file identity, offset and size; staging tokens are never public DTO fields.
The manifest revision remains stable while progress advances; the internal version
counter changes separately. Whole-file verification seals exactly one checksum per file,
including empty files, and requires every declared chunk receipt.

An admitted finalization worker binds one operation to the verified transfer. Control
guards check the exact manifest revision, sealed checksums, target, principal and receipt.
The transfer stays `publishing` through a commit decision and participant resolution.
The existing publisher atomically advances it to `committed` with the completed operation
receipt; abort marks a bound transfer `failed`. Missing binding or forged receipts cause
abort before commit. Recovery never reruns transfer admission or changes the accepted
manifest. Physical dataset finalization includes native result verification and guided
registration provenance; AFS finalization retains stable public file identities.

Migration 0032 retains completed `published_resources` independently of operation
request/result bodies. The row is inserted in the same control transaction as the
completed receipt and transfer state; neither prepared bytes nor a durable commit
decision expose these identities. Principal-scoped reads still require current native
authorization at the service boundary. Migration backfills existing completed receipts
and fails if their publication evidence has already been lost. The five transfer protocol
tests cover decided recovery, abort, visibility and result pruning with this migration
(`artifacts/t102-transfer-publication-integration.json`).

Pre-publication cancellation and expiry retain immutable receipts and audit history.
The control store cannot cancel or expire a publishing transfer: T103 must first resolve
its operation and report the durable decision. No method here deletes staging files.
Current generation/fence checks protect writes; ownership and canonical authorization
protect application reads. Cleanup will additionally need physical storage fencing.

Run pure checks with the configured development environment:

```bash
source dev/environment.sh
source dev/desktop-environment.sh
cargo test --locked -p openmis-domain --test transfer-rules
cargo test --locked -p openmis-server --lib services::transfers
```

The `openmis-server --test transfers` suite needs explicit control migrator/runtime
configuration and a PostgreSQL participant fixture (see [writer-fencing.md](writer-fencing.md)).
`OPENMIS_PARTICIPANT_A_ADMIN_URL` provisions fresh control databases;
`OPENMIS_CONTROL_MIGRATION_TEST_*` and `OPENMIS_CONTROL_RUNTIME_TEST_*` supply matching
cluster credentials. The publication harness additionally verifies the configured
`OPENMIS_PARTICIPANT_A_URL`, `DATABASE`, `ROLE` and `SYSTEM_IDENTIFIER`. It does not
mutate that participant. Missing dependencies fail explicitly. Keep credentials private;
do not source arbitrary fixture files as shell scripts. All tests retain their databases.


## T101 verified byte services

`ChunkServices` selects a configured participant from the immutable transfer resource.
Construction checks installation, generation and duplicate resources. Limits, deadlines
and a clock are injected; no component guesses a root or reads environment variables.
Requests bind manifest revision, global index, file key, file-relative offset, chunk
length, total file length and lowercase SHA-256 before accepting bytes. The participant's
file-size limit is checked before chunk staging or complete-file assembly.

An asynchronous reader feeds a two-item queue of 64 KiB buffers. A blocking storage task
owns its I/O permit through completion even if the request times out. Both sides verify
length and established-library SHA-256. Only an explicit, validated end marker counts as
EOF: a disconnect or dropped producer cannot turn partial input into an accepted chunk.
The staging participant synchronizes the file and directory before its receipt is saved.
Current authorization, expiry and writer generation are checked again after streaming.

Identical retries rehash the incoming stream and verify the existing private artifact;
they do not create another artifact on the normal replay path. Conflicting checksums
fail without overwriting the first receipt. Missing or corrupted accepted bytes report
unavailability. Concurrent first attempts may create an unclaimed private artifact;
only one receipt wins. Unclaimed artifacts and files completed just before revocation,
expiry or connection loss remain candidates for T103 fenced cleanup, never native content.
Short, oversized and invalid fresh streams remove their own partial artifact.

Accepted ranges are read in bounded index-ordered pages after owner and current access
checks. Whole-file verification first requires complete chunk coverage and an exact
checksum set, including empty files. It streams one source artifact at a time through
a paged metadata producer, verifies each chunk again and hashes the assembled file.
No whole payload or unbounded chunk inventory is buffered, and no SQL transaction is
held while receiving or copying bytes. A changed sealed checksum set conflicts.

The complete-file artifacts are private inputs to T102 publication, not successful
native registrations. Only after every file verifies does the control store seal the
checksum map and mark the transfer staged. Before durable publication admission,
interruption can leave unclaimed artifacts; retry can reconstruct them from accepted
chunks. After admission, storage journals own the artifact identities and recovery.
T103 must preserve journal-owned and committed content when cleaning staging.

The component suite generates deterministic input without buffering its source file,
checks its exact assembled bytes, and asserts at most 64 KiB per reader call. It also
covers Unicode and empty files, wrong ranges/length/hash, principal isolation, revoked
access after streaming, timeout, late expiry, corrupt staging and foreign installations.
This is not the 10 GiB memory/concurrency/handover qualification required by T109.

```bash
cargo test --locked -p openmis-server --test chunks
cargo test --locked -p openmis-coordination --test storage_participant
```

These tests additionally need `OPENMIS_STORAGE_TEST_ROOT`, an explicit absolute scratch
root. Each test creates isolated native/state/staging directories with spaces and Unicode
supported. The configured PostgreSQL fixture is the same as for transfer control tests;
no original openBIS installation is mutated.


## T102 publication components (in progress)

The native observer uses only fresh synthetic owners and the sole active patched
7.0.0 Java writer. `fixtures/manifests/openbis-7.0.0-physical-uploads.json` pins three
DSS cases: collection owner, space object, and collection-bound object. Four files
per case cover empty, binary, Unicode and colon-containing paths. Downloads, native
main/history/message rows, pathinfo hierarchy, signed CRC32, directory aggregate sizes
and exact filesystem timestamps are checked independently. The native API requires one
top-level upload entry: the multi-file probe supplies a folder, producing
`original/payload/<logical path>`. The first rejected flat upload remains in artifacts.
Native size reporting is asynchronous; evidence retains the initial observation and
requires the final complete size. Nine Python checks also reject corrupted evidence.

`StorageParticipant::stage_tree` copies verified staged files into a complete private
hierarchy with bounded buffers. It retains source artifacts, calculates SHA-256 and
established-library CRC32, captures actual timestamps, aggregates directory sizes, and
synchronizes files and directories. Paths, prefix collisions and entry/metadata limits
are checked before creating the tree. Failed, unadmitted trees remain private orphans
for T103; this method does not invent an unsafe cleanup authority.

`StorageChange::PutTree` is an ordered, whole-tree publication. Storage-intent v3 records
both the staged tree and the complete final native tree; existing v1/v2 journals remain
readable and are still used by their original operations. Later overlapping effects are
rejected, preserving the captured timestamps used by pathinfo. Preparation verifies the
complete staged inventory, and commit verifies the complete native inventory and hashes.
Abort removes only recorded children and can resume after an interruption. An extra or
replaced child is an integrity incident and is preserved. All 30 storage tests pass,
including four new tree cases (`artifacts/t102-tree-placement-integration.json`).
The placement planner locates the first missing ancestor through bounded metadata
reads, rejects existing destinations and non-directory ancestors, and journals every
required directory with the final tree. No publication directory is created early.

The main-database creation adapter supports physical datasets with configured store UUID,
share, and verified total size. It reuses native ownership, definition/property validation,
frozen checks, identifier allocation and retained transaction guards. It records the
observed physical flags, relative native placement, ownership history and owner updates.
The separate pathinfo adapter validates complete trees, directory totals, native text
limits, timestamps and CRC32; it previews native IDs without consuming sequences and
checks exact post-application rows. Pathinfo writes use batches of at most 256
rows; a 302-entry regression checks parents and complete coverage across batches. Six
isolated native catalog tests pass in `artifacts/t102-physical-batches.log`, including
a regression for unchanged container creation. These adapter checks are supplemented by the integrated worker tests below. Concrete
admission authorization for all transfer targets and AFS upload/replacement finalization
remain part of T102.


Migration 0033 records immutable, private finalization verification input. Only an
admitted, bound, undecided operation in the current generation can stage it. The
versioned worker supplies a format-tagged verification document and planned public
resource identities. Identical staging retries are stable; changed documents conflict.
The commit guard requires this record and compares its identities with the exact receipt.
Recovery reads it without rebuilding business commands. It is not a public transfer
representation or a substitute for native verification. The physical worker below
consumes it with a version-specific verifier. Five control tests, including six publication scenarios, pass with 0033
(`artifacts/t102-transfer-intent-integration.json`). A missing verification intent aborts
before commit; failed operations publish no resource identities.


`DatasetTransferServices` composes verified chunks, physical creation, pathinfo and
creation messages with the configured storage participant. All content copying and tree
synchronization finish before native transaction admission. Locked validation repeats
native owner permissions, lifecycle, type/property rules and workflow compatibility.
Store/share/resource bindings, clock, staging concurrency, deadlines and metadata budgets
are injected; the native `original/payload` wrapper is a pinned protocol convention,
not a deployment directory. No absolute root is embedded in the worker.

The private recovery document retains the original canonical dataset, physical placement,
pathinfo allocations and creation-message identity. The read-only verifier checks exact
native contents and original workflow receipt identity; the storage participant separately
checks the complete final tree and hashes. Recovery does not rebuild or rerun creation.
Dataset IDs stay hidden until the publisher atomically completes the operation, transfer,
and any process submission. Context comes from the immutable transfer target, never a
replacement context in the finalization payload.

Seven native integration tests now pass, with six integrated upload scenarios: ordinary
commit, abort and decided recovery; guided commit, missing source-required property and
guided recovery (`artifacts/t102-physical-verification-integration.log`). Recovery also
rejects changed physical flags, pathinfo checksums and creation messages until isolated
fixture contents are restored. Each uploads
four files through the chunk service and uses fresh native database copies and explicit
filesystem roots. The guided fixture deliberately keeps its source-required property
optional in native storage; missing input records field feedback and rolls back all native
rows and bytes. A separate controlled participant test covers eleven provenance scenarios,
including six transfer cases for mismatched context/result, omitted intent, head changes
and recovery (`artifacts/t102-guidance-integration.json`). These tests do not replace the
Java handover and large-file qualification in T109. T102 remains unchecked.

The full required check passes at this physical-worker checkpoint: 255 Rust and 810
Python tests, with 35 external cases excluded
(`artifacts/t102-physical-worker-check-final.log`).


Status reads now use `TransferAccess::check_visibility`, independently of the
write-specific target selection. Chunk reception, retries and complete-file verification
repeat write authorization before and after byte I/O. Revoking only write access preserves
readable status/progress while rejecting further writes, including a revocation during
streaming. All six chunk tests and five transfer protocol tests pass
(`artifacts/t102-chunk-visibility-integration.json`,
`artifacts/t102-transfer-visibility-integration.json`); the eleven controlled provenance
scenarios also pass again (`artifacts/t102-guidance-final-integration.json`).

AFS new-file staging now accepts a bounded map of complete verified files. It creates
shared missing parents once, rejects duplicate/prefix/overwrite collisions and reserved
bookkeeping destinations, and clears native derived caches. `AfsStager::stage_uploads`
resolves the canonical owner, checks native write access and pins the same configured
location and complete inventory used at admission. All nine pure AFS plan tests pass,
including the new upload case (`artifacts/t102-afs-upload-plan-final.log`). All 31 storage
protocol tests pass; the new case covers multi-file/empty uploads to fresh/existing owners,
commit/abort, cache preservation on abort, and interrupted-step replay
(`artifacts/t102-afs-upload-storage-integration.json`). The native AFS registration/history
suite now uses this staging entry point for initial content and passes
(`artifacts/t102-afs-native-upload-final-integration.log`). These are staging/composition
components, not completed AFS transfer finalization: stable public file identities,
transfer-bound AFS receipts/recovery, concrete transfer admission access and dispatcher
assembly remain within T102. Fenced cleanup and public routes remain T103–T105.

Migration 0034 adds stable mutable-file identities separately from content versions.
An object key includes the filesystem, inode, entry kind and native birth timestamp;
the public ID is opaque. Rename and in-place editing preserve that identity, while
copy and recreation allocate distinct identities. This profile requires Linux statx
birth-time support on the selected filesystem; missing support fails closed. Existing
v1/v2/v3 storage journals and version formats are unchanged.

The control registry retains historical object aliases and a checked current locator.
Observed listings can update at most 256 bindings under a real publication permit;
the control transaction checks its installation, generation, scopes and versions while
holding the installation read lock. Stale or foreign permits cannot overwrite a newer
binding. Every public read must still authorize the current native owner and match the
actual filesystem object; the locator grants no access. Native changes made during a
Java generation require checked observations after handover. Direct stale locators
must fail closed; broad handover reconciliation remains qualification work.

Workers seal exact before/after bindings before deciding. New IDs and replacement
aliases become visible only when the publisher completes the operation. Abort exposes
neither; decided recovery consumes retained input without restaging. Purge retires the
current locator while retaining identity history. Annotations project their current
owner through this binding, while immutable annotation audit events retain the owner
at the time of editing. Snapshot manifests remain unchanged.

All 32 storage tests pass, including object identity across rename, in-place changes,
private copying, publication and recreation (`artifacts/t102-identity-storage-fixed-integration.json`).
Four registry integration tests cover repeated/renamed observations, stale/wrong/foreign
permits, five creation/replacement commit/abort/recovery cases, immutable intent retries,
cross-owner annotation preservation, purge/recreation, stale bindings and conflicting
aliases (`artifacts/t102-identity-control-final-integration.json`). All-target coordination
Clippy passes (`artifacts/t102-identity-clippy.log`). These are control/filesystem component
tests; transfer-bound AFS worker composition, native admission and dispatch remain T102.

## Completed T102 services

`AfsTransferServices` consumes verified uploads, resolves parent or replacement IDs
against current authorized native observations, and pins catalog and complete-tree
revisions before admission. New uploads retain manifest order and reject overwrites;
replacement keeps the existing public ID and filename. Sealed file bindings, the native
AFS owner, creation messages, unchanged pathinfo state, bytes and typed transfer receipts
share one decision. Only the publisher exposes final resource identities. Descriptions
and named snapshot labels remain OpenMIS-only control records.

Recovery consumes immutable verification input; it does not rebuild the request or
allocate a second identity. Read-only queries compare complete native catalog/history
state and the exact message. Filesystem verification checks journal state and actual
contents even after a recorded participant resolution. Missing or changed evidence
keeps the operation unpublished. After Java handover, a native delete/recreate or atomic
replacement is a new object; paths alone cannot transfer an old ID or description.

`NativeTransferAccess` is the concrete admission adapter. Supply the restricted native
read pool, current access directory, publication barriers, file reader, configured AFS
and dataset placement, native rules and optional process guidance at assembly. It checks
native eligibility without writes, row locks or sequence allocation. A parent ID must
resolve to an active directory in the same owner/resource; replacement must match the
selected revision. Dataset staging validates native properties and exact published
process requirements without creating a submission binding. Finalization repeats the
locked checks. Status/progress uses current read visibility independently of write
eligibility or the original replacement revision.

`TransferDispatcher` receives the coordinator, publisher, chunk service and explicit
resource-to-finalizer mappings. It checks the exact job lease and existing operation
before private I/O. Decided recovery and terminal replay work after staging expiry;
undecided accepted work remains pending for fenced recovery. Production bootstrap stays
behind its qualification gate; public transfer routes are T105.

Run the four native suites with explicit `OPENMIS_MODEL_WRITE_FIXTURE`,
`OPENMIS_AFS_WRITE_FIXTURE` and `OPENMIS_STORAGE_TEST_ROOT` bindings:

```bash
cargo test --locked -p openmis-server --test afs_native --test afs_publication \
  --test afs_transfers --test physical_native -- --test-threads=1
```

All 20 tests pass (`artifacts/t102-transfer-final-native.log`), covering fresh/replacement
commit, abort and interruption; hidden identities; selected parents; stale revisions;
changed bytes after resolution; read-only admission and process requirements; and durable
dispatch after staging expiry. Required checks pass 256 Rust and 810 Python tests
(`artifacts/t102-transfer-final-check.log`), with one additional passing fixture startup
regression (`artifacts/t102-fixture-startup-check.log`). This is service-level evidence;
cleanup, public flows and large-file/handover qualification remain T103–T109.

## Cancellation, expiry and reclamation (T103)

`TransferServices::status` renders the public transfer DTO from retained control
progress and published identities. It rejects a concurrent state transition rather
than mixing snapshots. Native status authorization checks current read permission
without waiting on the transfer's own publication barrier. Canonical file content
and listing reads retain their separate publication barriers. Pending transfers have
an empty `published_resources` array; staging paths and tokens never enter the DTO.

`TransferServices::cancel` checks current visibility on every request and replay,
requires the manifest revision as a strong `If-Match`, and writes the stop intent
and typed receipt atomically. For staging transfers the receipt reports `cancelled`.
For a bound publication it reports `publishing`: the request sets the original
operation's cancellation flag, and only verified ABORT publication changes the
transfer to `cancelled`. A durable decision takes precedence over a stale revision
and returns `StopError::TooLate`; it never becomes a successful rollback claim.
Replaying a successful request returns its original receipt, while status reports
the current transfer state. Migration 0035 retains the immutable stop intent.

`TransferCleanup::expire` uses bounded keyset pages ordered by expiry and ID.
Expiry uses the same decision lock as cancellation and requests ABORT for undecided
publication. Decided operations remain available for recovery, and cannot starve
later expired transfers. Resuming a sweep uses its returned cursor; start a fresh
sweep to catch concurrent changes. Accepted chunk receipts remain immutable audit
records after expiry or cancellation.

`TransferCleanup::reclaim` delegates to the configured storage participant. It is
maintenance work requiring a verified physical writer fence, the current recovery
generation, and blocked admission. It is deliberately unavailable in an enabled
writer generation: a newly staged object may not yet have a durable chunk receipt.
No file age, expiry timestamp or absence of a claim alone grants cleanup permission.

Each cleanup page retains an installation row lock and a descriptor lease while
examining at most 256 staging-root entries. The returned in-memory cursor is bound
to the exact root identity and generation; restart from the beginning after a
process exit. Abandoned trees have a separate entry budget of at most 16,384.
Deletion checks ownership before each unlink and uses anchored descriptors and
captured object versions. The blocking task retains its locks and budget if the
caller disconnects. Recovery activation waits until that task releases its lock.
Repeated sweeps are safe; unknown names are retained, and unsafe links fail closed.

Cleanup retains every immutable storage-stage claim, including decided operations,
and accepted chunks belonging to nonterminal transfers. It never traverses the
native content root or recovery journals/backups. It reclaims unclaimed staging
files/trees and terminal-transfer chunks only. Historical claims and journals need
a separate evidence-retention policy; this service does not prune them. Migration
0036 indexes chunk tokens so each protection lookup avoids scanning the chunk table.

Validation includes the `transfers` server suite, native `afs_transfers` tests, and
`cargo test --locked -p openmis-coordination --test transfer_cleanup`. The last suite
requires the explicit participant/control fixture variables, `OPENMIS_FIXTURE_CONFIG`,
`OPENMIS_FENCING_PROBE`, and `OPENMIS_FENCING_OUTPUT_DIR` described in
[writer-fencing.md](writer-fencing.md). It retires an isolated fixture process and
checks orphan reclamation, retained pending content, symlink rejection, and lock
retention after caller cancellation. No original openBIS writer is changed.

## HTTP assembly (T105)

Construct `TransferHttpServices::new(chunks.clone())` from the exact chunk service
used by `TransferDispatcher`, then call `ServiceState::attach_transfers` with that
service and its queue before sharing the HTTP state. Authentication and the control
store must be attached. All six operations are advertised only with this explicit
assembly; the default executable retains its production qualification gate.

Creation atomically persists the reservation, commit decision and typed operation
receipt. It returns HTTP 202 with an operation `Location`; its completed result has
kind `transfer`. The creation receipt remains the initial reservation, including
its original expiry, while GET transfer returns current progress. Identical retries
check the original receipt before reapplying now-stale replacement eligibility and
still require current native visibility. Cancellation uses the same durable receipt
transport and the immutable manifest revision in a strong `If-Match`.

Chunk PUT is exempt from business receipts and If-Match. It requires a canonical
global index, a single Content-Length of 1–8,388,608 bytes, a lowercase SHA-256 digest,
and `application/octet-stream`. The route derives file/offset/length from the retained
manifest; callers cannot select storage coordinates. Invalid framing, encoded bodies,
and duplicate headers are rejected. The middleware bypasses JSON body collection only
for this exact matched PUT route. Authentication and configured chunk concurrency are
checked before reading payload. The pull-based adapter rechecks the session between
64 KiB slices; the existing sink retains its two-buffer queue and verifies actual
length/checksum before fsync and acknowledgment. No SQL publication transaction is
held across incoming bytes. Per-request and per-chunk deadlines both apply.

Chunk list cursors are opaque and bind principal, transfer, page size, manifest and
observed progress version. New accepted progress invalidates an old cursor. GET transfer
uses the manifest revision as its ETag for cancellation/finalization; the chunk listing
has a separate progress ETag. Finalization requires matching If-Match and body manifest
revision, queues only typed checksums, and delegates publication to the existing
worker. Recovery resumes durable decisions before reading staging. Current sessions,
original native owner access and current published-resource placements gate receipts.
The HTTP layer has no native write pool.

T105 validation passes in `artifacts/t105-validation.json`: ten control tests, 25
native AFS/physical cases, the expanded HTTP composition for all three target modes,
and full project checks. The earlier T100–T103 sections describe their original
service-level checkpoints; HTTP assembly is now implemented. Large-file qualification
across every client and handover remains T109, and production qualification remains T150.

## Native acceptance driver

The isolated file scenarios use the same `worker::maintain_claim` routine as the
production worker. Both dispatch and fenced recovery renew the current durable job
claim during large-file verification. Renewal cannot revive an expired claim or
replace physical fencing. A failed scenario retains its first error and any handover
error in `failure.json`; unresolved work keeps its writer inventory for recovery.

Private file-scenario settings may set `session_lifetime_seconds` between 60 and
86,400 seconds (default 1,800). Set an adequate explicit lifetime, such as 7,200
seconds, for a 10 GiB measurement. Use an optimized executable for this workload;
debug-build full-file hashing can exceed the existing read deadline. The lifetime
setting affects newly issued fixture sessions only; existing sessions retain their original expiry and normal stream
authorization checks. Whole-process RSS measurements do not measure the separate
per-stream payload allocation budget.
