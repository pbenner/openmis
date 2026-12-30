# File and snapshot implementation

T098 provides pure file rules, immutable snapshot manifests and the verified 7.0.0
layout/effect mapping. T099 adds storage mutation execution and coordinated publication for the verified
reference profile. T100–T103 add durable transfers; T104 adds the fifteen file and
snapshot HTTP operations. Capabilities require explicit authenticated service and
worker assembly; pure rules alone advertise no mutable-file support.

`domain::files` separates a file's lifecycle from availability and distinguishes
mutable entity content from registered dataset content. Changes require the exact
resource revision; targets cannot overwrite existing entries or move a directory
into itself. Native access, lock-time state and publication checks remain mandatory
in the adapter. Logical paths start at an owner root, preserve Unicode exactly,
and reject traversal, empty components, control characters and backslashes. They
are bounded to 4096 UTF-8 bytes and never represent a host filesystem root.

`domain::snapshots` owns an immutable, bounded manifest of adapter-captured file
versions. Tokens are opaque; neither modification times nor snapshot filenames are
incrementing version counters. Missing native attribution remains missing. Private
storage references are internal inputs and must not enter public DTOs. The manifest
constructor does not capture bytes or establish their availability.

The [native reference manifest](../fixtures/manifests/openbis-7.0.0-afs-lifecycle.json)
pins the AFS server and transactional filesystem library from the release bundle.
Its retained observations cover 16 stages under a new synthetic owner, through the
sole active Java writer. Bytecode inspection and API observations establish:

| Operation | Native behavior |
| --- | --- |
| Snapshot a file | Copies its current bytes into a sibling `.afs.snapshots/<filename>/<native-name>` directory |
| Snapshot a directory | Rejected as a non-regular file; an owner manifest requires separately captured files |
| Write shorter content | Retains the old trailing bytes until explicitly truncated |
| Replace/truncate | Preserves explicit snapshots; does not automatically snapshot the old content |
| Move, trash, restore | Relocates associated snapshot copies |
| Copy a file | Copies current bytes without its sibling snapshot history |
| Copy a directory | Copies the subtree, including snapshots inside that subtree |
| Purge | Removes the file/subtree and its associated snapshots |

An immutable manifest is not a promise that a native purge can never remove bytes.
A later missing retained version must be reported unavailable. Never substitute
current content or an empty successful download. The native snapshot filename uses
local time and collision handling; it does not supply a UTC instant or an actor.
The pinned API has no per-file description or named owner-level snapshot operation.
T099 uses OpenMIS-only control-store annotations and grouped manifests for those
features; their labels and attribution remain distinct from native file facts and
are not visible in openBIS. The native rule adapter therefore rejects metadata
changes: they are control-store operations, not invented sidecars or native columns.

Additional native catalog observations in
`artifacts/t099-afs-native-catalog/observations.json` show one internal FILES dataset,
one physical-storage row, one ownership-history row and one creation message. Later
file operations leave these rows unchanged and create no per-file database history.
The C05 expectations compare exact native history deltas, including empty deltas,
and preserve absent native authors. Rust publication/recovery is tested at the participant/composition boundary;
complete handover qualification remains T109.

T099 also provides a bounded, ordered AFS operation planner. Its tests compare full
directory trees against the retained native lifecycle observations, including
snapshot-directory cleanup. Further native observations cover trash name collisions,
recursive directory merges, and cached hash invalidation. The planner retains
version preconditions and explicitly models cache copies, snapshot relocation and
empty-directory removal. It accepts a formatter for the configured native timezone;
it never derives that timezone from the worker process. These plans still require
native owner authorization. The coordination AFS adapter stages required copies
before publication and submits ordered effects with complete tree inventories.
Version 2 storage intents record each completed step durably; recovery skips that
prefix before continuing overlapping moves. Final verification compares the complete
tree, and handover recognizes the completed step receipts. Original version 1
journals remain readable. The storage and coordinator suites exercise interruption,
abort, stale inventories, two-database commit and completed-journal handover checks.
The native owner adapter now locks and rechecks current rights and lifecycle state,
registers FILES only on first access, and preserves existing catalog locations.
Native-copy integration verifies registration fields, ownership history, transaction
binding, collection placement, no later owner updates, and immutable-data write denial.
Batch preparation allocates distinct native IDs and validates shared collection state
before applying any registration; all affected owners are checked again afterward.
Directory timestamps are pinned separately from directory identity so mixed file/directory
trash collisions use the observed native suffix. Final observation size is budgeted
before admission. The current AFS staging bridge binds owners within one participant.
A lower-level cross-participant copy primitive retains an unchanged source inventory
in the same decision; native cross-participant AFS move assembly remains pending.

Ordered inventories can also capture an absent root with existing, pinned ancestors.
Its complete directory hierarchy and first file then publish through the same durable
decision. Abort removes only staged artifacts; restart resumes journaled directory
creation. Replacing an observed ancestor fails admission.
The catalog component in `services::files` prepares all three native databases, binds
observed locations to locked catalog locations, and rechecks permissions and auxiliary
identities immediately before preparation. Its integration test combines native
registration, creation message, path-info and initial bytes in one four-participant
decision, including abort after permission expiry and recovery after partial resolution.
Changed locations and wrong path-info identities fail before admission. This component
does not yet provide the complete public file service.

Migration 0029 implements control-only annotation revision history and immutable
named snapshot manifests. Trusted workers seal their exact intent and receipt template
before the commit decision. Metadata becomes visible only when the publisher completes the
operation and releases its barriers. Recovery consumes the sealed intent without
rerunning the request. Omitted annotation fields remain unchanged; stale revisions,
duplicate group identities and missing intents prevent commit. Attribution records
the OpenMIS principal and decision time, separately from native file facts. Private
manifest storage references are not public response fields. The internal store
methods grant no native access and require the server's authorization and publication
checks. Group retirement is implemented below; HTTP integration remains T104.

Grouped capture now creates all native snapshot copies through one bounded operation
plan and seals their exact retained versions in private references. Empty files are
preserved. Duplicate selections and combined plan budgets fail before byte staging.
A read-only committed-files capability can inventory the authorized owner for version
resolution. The resolver binds the manifest token, resource, owner root and exact native
object version; it follows in-owner snapshot relocation but never substitutes active
content, a recreated file with identical bytes or another owner's content. Missing
retained versions remain unavailable. API authorization and publication permits still
surround inventory capture and pinned downloads.

The native catalog integration harness publishes grouped copies and their control-only
manifest in the same four-participant decision. Abort publishes neither; later snapshots
leave the native owner, FILES dataset and messages unchanged. This harness uses fixture
file identities; public file identity and routing are still pending. Snapshot receipt
construction now uses the control operation revision. The decision supplies its exact
UTC timestamp before sealing the result digest; publication verifies that completed
receipt against the immutable template and decision. Recovery and retries retain the
same attribution. Forged actor/time values are rejected, and an expanded receipt that
exceeds its result budget causes a durable abort rather than an incomplete publication.

Snapshot-group deletion is a revision-bound control-store retirement, appended in
`0030_snapshot_deletions.sql`. It hides the group only when the deletion operation
publishes; the original manifest, immutable deletion attribution and native retained
versions remain. Its typed deletion receipt reports `purged: false`. Missing intent,
stale revision, wrong owner, forged purge results and abort leave the group visible.
Recovery and retry preserve the same recorded outcome. The native composition test
includes commit and abort with all four participants and identical native inventories,
owner/catalog rows and messages (`artifacts/t099-snapshot-retirement-verified.log`).
The future transfer migration is `0031_transfers.sql`; no applied migration is rewritten.

The entity-file wire contract separates optional `description`, JSON-text `metadata`
and `annotation_modified` from native `modified` facts. The annotations are visible only
in OpenMIS; their presence does not imply any native openBIS field or native authorship.

`AfsOwnerReader` observes authorized native owners using repeatable-read, read-only
transactions. An owner with no FILES dataset remains empty: the reader neither locks
rows nor consumes sequence values or registers data. Existing locations come from the
native catalog, including historical/custom shard paths. Missing or inaccessible owners
are nondisclosing; frozen owners remain readable. Native decoding has explicit byte and
time budgets.

`AfsReadServices` surrounds that catalog observation and bounded filesystem inventories
with the same publication permit. It checks native authorization and both inventories
again before returning. The filesystem capability is tied to the permit's installation
and storage resource; another publication instance's permit is rejected. A registered
owner with missing storage is unavailable, rather than an empty listing. The result is
an internal observation with private versions, not a serializable API response. Public
file identities, DTO assembly and mutable-file HTTP routing are still pending.

`AfsStager` accepts logical commands and canonical owners. It derives source/destination
access modes from the command, checks every owner's authorization before copy staging,
and resolves physical locations through the catalog and injected participants. Only an
unregistered owner uses the configured initial placement; unexpected pre-existing bytes
at that location are rejected. Existing locations are preserved verbatim. Initial and
cross-owner composition tests use this service (`artifacts/t099-stager-integration.log`,
`artifacts/t099-stager-cross-owner.log`). Locked admission must still recheck current
rights/lifecycle, requested revisions and complete storage before-images. Commands
spanning different storage resources currently fail as unsupported; no cross-filesystem
move behavior is inferred from same-storage evidence.

Restored native integration tests cover read-only connections, locked native rows,
custom locations, revocation, capacity, empty reads, withheld publication, abort, commit,
recovery and missing committed roots (`artifacts/t099-owner-reads-bounded.log`). A
separate capability test checks inventory bounds, mismatched permits and symlink
rejection (`artifacts/t099-read-capabilities-integration.json`).

Initial AFS registration uses the verified `IOUtils.getShards` placement convention
through the already locked `md-5` 0.11.0 crate. This is native path compatibility,
not an authentication or integrity primitive. Existing catalog locations remain
authoritative and are never reconstructed from hashes. Private copy staging uses
the storage participant's bounded buffer and SHA-256 verification; it publishes no
native bytes until a coordinated commit.

Run the component checks with the configured development environment:

```bash
cargo test --locked -p openmis-domain --test file-rules
cargo test --locked -p openmis-compatibility --test afs-rules
uv run --frozen pytest -q tests/test_native_files.py
```

Reproduce the native-only observations using explicit absolute paths:

```bash
uv run --frozen python tools/native_file_observations.py \
  --reference-config "$REFERENCE_CONFIG" \
  --profile "$PATCHED_PROFILE" \
  --patch-manifest "$PATCH_MANIFEST" \
  --output "$FRESH_OUTPUT_DIRECTORY"
```

The tool checks the patched reference, AFS library digest and sole writer before
creating a fresh synthetic space/type/owner. It preserves previous reports, reads
back exact bytes and verifies snapshot retention independently. It does not hand
ownership to Rust, modify existing research records or certify Rust AFS recovery.

The observation tool also accepts `--suite placements` or `--suite collisions` to
run fresh focused probes. The reference manifest retains their reports and digests.
These probes establish collection placement and mixed file/directory trash behavior.
`--suite cross-owner` additionally checks file and directory copy/move between fresh
owners on the same native AFS storage. A file copy omits its history; a file move
relocates it. Both directory operations retain nested snapshots. First destination
registration adds its FILES dataset/message; later operations leave catalog and owner
rows unchanged. The native API's missing-owner-root listing error is recorded explicitly.
These observations do not establish cross-filesystem move behavior.

The Rust planner reproduces all four recorded cross-owner transitions. The native
composition harness also exercises file/directory copies and moves, an aborted first
destination registration, unchanged auxiliary rows and idempotent replay through the
four configured participants (`artifacts/t099-cross-owner-publication-composed.log`).
Its source and destination owner permissions are checked separately; both owner scopes
participate in publication. This remains component evidence, not public API acceptance.

For the native catalog/publication integration tests, create auxiliary templates
alongside an existing isolated metadata-copy fixture:

```bash
uv run --frozen python tools/file_write_fixture.py \
  --reference-config "$REFERENCE_CONFIG" \
  --copy-manifest "$OPENMIS_MODEL_WRITE_FIXTURE" \
  --profile "$PATCHED_PROFILE" \
  --patch-manifest "$PATCH_MANIFEST" \
  --manifest "$OPENMIS_AFS_WRITE_FIXTURE"
cargo test --locked -p openmis-server --test afs_native --test afs_publication --test file_extensions
```

Export the two fixture variables and `OPENMIS_STORAGE_TEST_ROOT` as explicit absolute
paths before testing. The auxiliary manifest must be new and reference the same
metadata-copy manifest. Each test uses fresh database clones and an isolated storage
root. The active Java installation remains the sole writer to its original database;
these restored-copy tests do not certify a complete native handover.

## Mutable-file HTTP and worker assembly (T104)

`EntityFileServices` and `SnapshotServices` expose bounded native-authorized reads.
`FileSubmissionServices` performs read-only admission visibility checks; it receives
no native write or filesystem staging handle. Attach the reads with
`ServiceState::attach_entity_files` and `attach_snapshots`. After registering
`FileMutationDispatcher`, attach its queue and submission service using
`ServiceState::attach_file_queue`. Canonical record services supply current operation
receipt visibility, including the current owner of a subsequently moved file.

`FileMutationServices` shares explicit `AfsWorkerDependencies` and
`AfsWorkerSettings` with transfer finalization: native/catalog/read/staging services,
control storage, one configured storage participant, verified auxiliary identities,
concurrency and deadlines. Its clock and native local-time formatter are injected;
there is no process-timezone or filesystem-root fallback. Transfer assembly retains
its earlier type aliases for compatibility. The worker resolves an existing durable
request before staging, rechecks native write permission and revisions under locks,
and coordinates all three native databases and storage. Opaque identities and
OpenMIS-only extensions publish with the final operation receipt.

Migration 0038 stores immutable private worker verification input. Recovery checks
native catalog/message/path-info evidence, the full storage journal, object identity
bindings and the exact typed receipt. Directory creation and copies stage complete
trees so their after-image identities and timestamps are known before decision.
Renames retain directory timestamps when no child effect changes them. Native trash
merges return the surviving directory identity and retire consumed source identities;
unknown final directory timestamps remain null in the sealed receipt. Structural
revisions still match the completed tree, and GET reports its observed timestamp.
Copying creates new file identities without copying OpenMIS annotations.

Snapshot creation takes the owner's file-list ETag, captures active regular files,
and publishes its native copies and control-only manifest together. Deleting its
label keeps immutable audit metadata and retained native versions. Version-pinned
downloads never substitute current bytes. Public DTOs and operation responses contain
no native storage roots, object keys or private manifest references.

The native-copy suites can be run with the explicitly configured fixture manifests:

```bash
cargo test --locked -p openmis-server --test afs_transfers --test afs_publication \
  --test file_extensions -- --test-threads=1
```

The tests exercise all fifteen public operations, duplicate/lost-response replay,
post-decision recovery, recursive mutations, native trash collisions/merges, revision
conflicts, lock-time permission expiry, current receipt permissions, paged manifests,
retirement, range downloads and unavailable bytes. Large-file and handover
qualification remain T109; production qualification remains T150.

## Native streaming measurements (T109)

The file scenario runner uses a separate physical-copy installation with explicit
`OPENMIS_FILES_SETTINGS`. Its absolute settings bind the patched reference, control
database, storage roots, catalogs, executable and evidence directory. Run one case
at a time on that installation; the runner takes its scenario lock and physically
retires each writer before starting the other application.

```bash
OPENMIS_SCENARIO_CASE=transfer-large \
  cargo run --locked --release -p xtask -- scenario files --size 10GiB --include-afs-lifecycle
```

This case sends an incomplete chunk body, restarts the HTTP service, resumes from
durable accepted ranges, streams the completed download, cancels a second transfer,
and checks all 10 GiB through native Java AFS after handover. A second principal
issues real public search requests throughout upload and download. The report keeps
all attempts, including interruption errors, and records Linux RSS/high-water samples
for service and dispatcher processes in the configured broker's PID namespace.

Whole-process RSS includes catalogs, indexes and other service state. It does not
measure payload allocations in isolation or certify the 16 MiB per-stream target.
That distinction is explicit in the report. An individual case result does not
produce the full `artifacts/acceptance/us4.json` qualification artifact.

Use the optimized executable in the private scenario settings as well as the
launcher when measuring large files. The fixture's `session_lifetime_seconds`
defaults to 1,800; long runs can select a longer lifetime before issuing sessions.
Fixture dispatch and recovery maintain job leases through the same helper used by
the production worker. Restarting a failed workload does not authorize discarding
its durable decision, staging journal or native publication.

Physical dataset finalization owns its freshly assembled file copies. After the
complete private dataset tree is verified and synced, it consumes those copies;
accepted upload chunks remain available for recovery. Interrupted assembly leaves
private artifacts for physically fenced cleanup. Unclaimed files still block writer
handover until their state has been resolved.

The file compatibility scenarios compare actual public HTTP observations with Java
AFS after physical retirement. The lifecycle driver checks each intermediate action
and the reverse Java-edit → OpenMIS direction; the snapshot driver checks retained
versions through relocation, trash and whole-file purge. Their reports distinguish
the native file timestamp and absent native actor from OpenMIS-only annotation and
snapshot attribution. A failed or unexecuted case cannot contribute passing evidence.

Browser-manager download checks use a loopback TLS forwarder because Chromium can
bypass Playwright's intercepted transport for downloads. The fixture uses `openssl`
to create a temporary certificate in a private case directory and trusts only that
certificate's public-key pin in its isolated browser process. The application link,
session cookie, upstream status and streamed bytes remain unchanged; the saved file
is hashed independently. The report retains these network download observations.

Availability scenarios use newly registered physical datasets. The native Java API
sets archived metadata; two selected files are retained outside the native store
while missing/archived reads are observed, then restored with their inode, digest
and enclosing directory timestamps checked. This qualifies unavailable-content
handling, not an archive backend. Existing linked/container fixtures are read only.
The reference DSS can return HTTP 200 with an HTML error page for unavailable
content. Evidence retains the transport status and error body separately; that
response does not count as a successful file download.
The preservation comparison covers native records, history, storage references and
unrelated files under the explicitly configured committed root. Full observations
also retain staging and fencing probes, which are outside that research-file scope.

After every required native case has passed, collect the recorded story evidence:

```bash
uv run --frozen python tools/files_acceptance.py --workspace "$PWD" \
  --progress artifacts/t109-validation-input.json \
  --output artifacts/acceptance/us4.json
```

The collector requires all 35 named cases and verifies the selected reports and
validation-log digests. Missing cases, failed runs, changed evidence, altered native
schemas or fabricated browser replies stop collection. Each case retains its own
executable/source identity; this story report is not final compatibility certification.

Download output uses the same bounded frame assembly for immutable dataset files and
mutable/native-version files: at most 1 MiB per HTTP frame, assembled through 64 KiB
positional storage reads. Current session, permission and publication checks surround
each frame; access revoked during assembly discards that frame before output. Storage
identity checks still run for every positional read. This avoids repeating full
database authorization for every 64 KiB while preserving backpressure and bounded
revocation checks. The constants belong to the shared HTTP download implementation;
they are independent of installation paths, upload manifests and configured file limits.

Native acceptance resource budgets are separate from product transfer limits. The
private scenario settings may set `preservation_max_total_file_bytes` to a positive
signed-64-bit byte count when retained runs exceed the default aggregate budget of
four times `max_file_bytes`. Snapshots still hash every retained file and fail on
budget exhaustion; no files are excluded or deleted to make acceptance pass. The
selected budget is recorded in each case report. The 10 GiB workload also persists
its completed OpenMIS measurements before native handover, without marking the case
passed until the independent native readback and preservation checks succeed.

The small native AFS fixture previously used a 384 MiB JVM heap/direct-memory budget
and exhausted direct buffers on 8 MiB reads. This workload uses an explicit isolated
AFS profile with `-XX:MaxRAM=2g -Xmx1g -XX:MaxDirectMemorySize=1g
-XX:ActiveProcessorCount=2`. It is activated through the ordinary exclusive handover,
with configuration hashes and actual JVM argument observations retained alongside
acceptance evidence. Native libraries and the selected null-array history patch are
unchanged. These are fixture resource settings, not OpenMIS deployment defaults.

The completed T109 run selects 35 passing cases in `artifacts/acceptance/us4.json`.
Its progress input was copied to `artifacts/t109-validation-input.json` before
collection, so later status updates do not invalidate that recorded input hash.
