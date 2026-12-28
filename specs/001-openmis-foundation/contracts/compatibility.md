# Compatibility, Handover, and Recovery Contract

This contract defines acceptance obligations for FR-001–FR-007, FR-023–FR-025 and the
7.x file capabilities in [spec.md](../spec.md). It refines the state machines in
[data-model.md](../data-model.md). These are design requirements, not certifications.

## 1. Candidate releases and required evidence

| Candidate | Immutable inputs | Fixture database |
| --- | --- | --- |
| openBIS 7.0.0 + local null-array history patch 1, sole initial target | `openbis-release-7.0.0+1782999440.tar.gz` plus the exact local patch; identities pinned in [sources.lock.json](../../../references/openbis/sources.lock.json) and the patch manifest | PostgreSQL 18.7; patched native fixture verified; OpenMIS compatibility pending |

On 2026-12-28 the user authorized local patch
`openbis-7.0.0-openmis-null-array-history-1` for the native nullable-array history bug.
All OpenMIS development and new native acceptance work MUST use the pinned release
plus that exact patch, identified
separately by the [patch manifest](../../../fixtures/manifests/openbis-7.0.0-null-array-history.json)
and [patched candidate profile](../../../fixtures/openbis-7.0.0/compatibility-profile.patched.json).
Preserve the original archive, original profile and historical evidence. Patched and
unpatched server hashes are not interchangeable. The patch changes one Java reader
method; it does not change native schemas, stored values or acceptance obligations.
Full compatibility remains uncertified.

The effective server JAR SHA-256 is
`8188c218ef15941af5992c7d7dedf018ba3bff0bc8c4e93de71c4ca6c6d70cab`.
Fixture setup and assessment MUST verify the installed AS/DSS library copies against
the patch manifest before using the installation as the current reference. A plain
`7.0.0` version string or `--target openbis-7.0.0` does not distinguish the builds.
Missing or mismatched patch evidence blocks acceptance against the patched profile;
it must not silently select the unpatched profile. Original fixtures remain available
for provenance, negative tests and explicit upstream comparisons.

Version 7.1.0 and other releases are deferred. Their fixtures and acceptance runs are
not required for initial certification, and they MUST NOT be advertised as supported.

Use the downloaded release bundle's installer and bundled sources together with the
tracked patch source as the reference inputs. A full Git checkout or Software Heritage tree is optional supplementary evidence.
The upstream tag commit retained in the lock file MUST NOT be presented as this build's
verified source commit without evidence linking them. `CompatibilityReport` records the
original archive in `release_bundle_sha256`; its referenced profile and evidence MUST
also identify the local patch and effective server digest. Do not put a server JAR
digest in the release-bundle field. `source_commit` is null until verified.
The digest may be null for an unidentified baseline reported as incomplete/incompatible,
but a compatible report MUST name the verified reference bundle's SHA-256. A null source
commit alone does not disqualify an otherwise fully evidenced compatibility profile.

The PostgreSQL pairing MUST follow the frozen installer. Its database library's default
accepted majors are `11 15 18`; this resolves the archived README/RELEASES disagreement
in favor of 18 for the reference fixture. Pinned PostgreSQL 18.7 and Java 21 runtime
probes passed; [the runtime manifest](../../../fixtures/manifests/openbis-7.0.0-runtime.json)
records the evidence. Do not override the native version check. A runtime probe is not
native database compatibility certification.
Freeze release bundle and installer checksums, observed build identity, PostgreSQL patch
versions, and container digests in fixture manifests. The reproducible native installation
now records schema revisions `213` (openBIS), `001` (messages), and `010` (path-info) in
[the fixture manifest](../../../fixtures/manifests/openbis-7.0.0.json). These are observed
values for the pinned baseline, not a claim that other installations are supported.

Before a candidate can admit production writes, its manifest MUST contain:

- Release bundle, installer and effective server digests, required patch ID and manifest,
  observed runtime/build identity, and an inventory
  of inspected bundled source/resources with provenance and explicit coverage gaps.
- Native database-version records and migration inventory established from bundled
  source/installer resources and a reproducible installation; database structure dumps
  and fingerprints for every participating
  database, including tables, columns, sequences, constraints, indexes, views, functions,
  and triggers. Check database schema identity separately from expected mutable sequence values.
- Configured authentication and effective authorization behavior, generated values,
  validators, protected/internal definitions, history, and deletion/restoration rules.
- Storage UUIDs, shares, committed layouts, file versions, trash/snapshots, transaction
  journals, message queues, and all enabled auxiliary databases and maintenance behavior.
- Passing results for this contract's differential, round-trip, and recovery cases,
  with exact adapter and fixture revisions bound to the patched candidate profile.
  Include native read/update/history comparisons for nullable string, integer, real
  and timestamp arrays. Existing unpatched receipts cannot qualify the patched build.

Unknown revisions, additional unverified database objects, or required unimplemented
behavior MUST produce an unsupported profile. They MUST NOT trigger automatic database schema
upgrades, destructive normalization, or a claim that every 7.x installation is supported.
An unavailable full repository alone MUST NOT block implementation or fixture preparation.
When required behavior cannot be established from bundled resources and native observations,
obtain additional evidence for that gap; keep the affected capability uncertified until
its required evidence and tests pass.

## 2. Canonical data and storage boundaries

Rust adapters MUST read and write the pinned native database schema directly, preserving native
identifiers, allocation semantics, attribution, values, relations, history, and lifecycle
state. No OpenMIS tables, columns, indexes, migration markers, or helper functions may be
added to a legacy database. OpenMIS coordination and derived data belong in the separate
control database; operational PostgreSQL roles are not research identities.

Physical installation roots MUST come from validated configuration or verified installation
metadata. Keep native relative layout rules and any required interpretation of stored
absolute references in the versioned adapter, with evidence and round-trip tests. Do not
copy upstream machine-specific deployment paths into OpenMIS or rewrite native references
for portability. The [configuration contract](configuration.md) governs root resolution,
path containment, ownership and relocation evidence while preserving these native rules.

The inventory MUST cover arrays, JSON metadata, multivalued references/vocabularies,
unique assignments, semantic annotations, and 7.x internal-type protections. Materials
are removed in 7.x: residual pre-7.x material content indicates an unsupported migration
state, to preserve untouched and report rather than silently reinterpret.

DSS dataset bytes are immutable after registration. AFS entity files have separate
mutable operations, snapshots, trash, and immutable-state rules. An AFS endpoint MUST
NOT mutate immutable DSS content. Configured pathinfo, messages, and multi-dataset archive
databases are legacy participants, not disposable OpenMIS caches. OpenMIS MUST preserve
their meaning when the corresponding capability is enabled.

New metadata model activation additionally requires the exact source-maintainer approval defined
in [schema-governance.md](schema-governance.md). Native compatibility and local permissions
do not replace that approval. Existing research data and native definitions are preserved;
they are not silently deleted or represented as upstream-approved catalog content.

The initial Rust storage adapters operate with Java mutators offline. Before takeover,
the outgoing service MUST resolve its own journals and queues. OpenMIS then uses durable
staging and recovery records outside the committed legacy layout. Before handback, all
OpenMIS publication work MUST finish and the upstream service MUST recognize the resulting
committed data. An unmodified AFS service pointing to a stopped AS is not an accepted
implementation of this contract.

Sources: [7.x changes](https://openbis.readthedocs.io/en/7.x/system-documentation/changelog/CHANGELOG.html),
[AFS configuration](https://openbis.readthedocs.io/en/7.x/system-documentation/configuration/afs-server/configuration.html),
[AFS archiving](https://openbis.readthedocs.io/en/7.x/system-documentation/configuration/afs-server/archiving.html).

## 3. Durable mutation protocol

Every mutation has one durable operation identity, a principal-scoped idempotency key,
canonical request identity, allocated result identifiers, complete participant list,
target-resource set, and recorded coordinator generation. Reusing the key for different
intent is rejected. Retries with identical intent inspect the same operation rather than
repeat its effects; completed keys retain a tombstone even after large responses expire.

1. Commit the operation intent and participant transaction identifiers to the control
   database before preparing any participant. Establish resource publication barriers.
2. Stage bulk bytes durably before holding short-lived metadata transactions. Lock and
   validate native state, permissions, preconditions, and required invariants. Each file
   participant MUST durably retain enough state to complete either decision after a crash.
3. Prepare all affected PostgreSQL transactions and file participants. The exact prepare
   result and participant identity MUST be recoverable independently of the request process.
4. If every participant can commit, persist an irrevocable COMMIT decision and the intended
   result in an ordinary committed control-database transaction. Otherwise persist ABORT.
   The decision store MUST NOT await a prepared transaction of its own to learn the decision.
5. Resolve every participant according to that durable decision. Mark completion and return
   success only after all required effects are published and their result is verifiable.

No transition from COMMIT to ABORT is permitted. Connection loss or a request deadline
does not establish failure. Cancellation after a commit decision reports that completion
must continue. A participant timeout before a decision may initiate abort; it cannot reverse
an existing commit decision. Arbitrary external rollback of OpenMIS-owned prepared
transactions is outside supported operations and must be detected as an integrity incident.

Recovery MUST first fence the former owner as specified below. It then reads the immutable
decision and inventories all declared participants, including PostgreSQL prepared
transactions. If there is no decision, recovery may durably choose ABORT only after it has
excluded a still-active former owner and established every participant's recoverable state.
If a decision exists, recovery finishes it; it never resubmits the original business mutation.
An absent prepared transaction alone does not distinguish committed, rolled-back, and never
prepared states. Use recorded resolution evidence and native result checks; otherwise keep
the operation in recovery and block affected publication and handover.

Prepared transactions require a configured positive capacity, bounded admission, age/lock
monitoring, and a recovery owner able to finish them promptly. Capacity exhaustion applies
backpressure before accepting further mutations; it does not fall back to independent commits.
Sources: [PostgreSQL prepared transactions](https://www.postgresql.org/docs/18/sql-prepare-transaction.html),
[upstream AS/AFS transactions](https://openbis.readthedocs.io/en/7.x/software-developer-documentation/apis/java-javascript-v3-api.html#two-phase-commit-transactions-as-and-afs-no-dss).

## 4. Fencing a stale coordinator

A control-row epoch or expiring lease alone cannot prevent an old process from issuing
legacy SQL or resolving a prepared transaction. The first implementation MUST use the
following database-enforced ownership boundary:

- API replicas have no legacy mutation credentials. A coordinator shard holds distinct,
  non-superuser PostgreSQL login roles for its current ownership generation on every
  database participant. A generation may process multiple operations; roles need not be
  created for every request. It has no CREATEROLE privilege and cannot assume another
  generation's mutation or recovery role.
- A restricted installation/fencing controller owns role management and serializes
  ownership transitions. Before transferring a failed shard, it disables the old login
  roles, removes usable SET ROLE paths, terminates their existing sessions on every
  participant, and verifies absence of those sessions. Network policy also denies the
  old worker's database access. A role set to NOLOGIN alone is insufficient.
- Only after this evidence is complete may a new generation accept ownership. The old
  worker cannot reconnect, prepare more work, commit, or roll back its prepared work.
  Old prepared transactions are left intact until the recorded decision is resolved.
- A restricted recovery executor resolves old prepared transactions using the original
  owner identity through controlled role assumption, or an equivalently restricted
  privileged connection. This capability is never given to old workers or public APIs.
  Test the selected PostgreSQL permission arrangement on the verified 7.0.0 fixture major.
- Apply equivalent fencing to file publication: mutation workers do not hold unrestricted
  writable storage mounts. The storage participant accepts finalization only for the
  current recorded generation and durable decision. Before taking over a storage worker,
  stop/fence the old process and its write access; a token checked only before a long
  filesystem operation is not sufficient protection.

If any database or storage participant cannot be fenced and verified, recovery ownership
MUST NOT transfer. The service remains unavailable for affected mutations. Suspicion,
elapsed lease time, and an unavailable host are not evidence that old writes have stopped.
All role/credential actions remain installation operations, never arbitrary commands
accepted from the application API.

This provides an enforced boundary for stale processes, not protection against a malicious
database administrator. Advisory locks may serialize cooperating OpenMIS work but cannot
replace this boundary. Sources: [role login semantics](https://www.postgresql.org/docs/18/sql-createrole.html),
[backend termination](https://www.postgresql.org/docs/18/functions-admin.html),
[advisory locks](https://www.postgresql.org/docs/18/explicit-locking.html).

## 5. File publication and reads

PostgreSQL commit does not atomically publish POSIX file changes or independent database
commits. A file participant MUST journal staged bytes, target paths, native version/trash
effects, and the decision before publication. Its prepare acknowledgment promises durable
recovery; publication and replay MUST be idempotent and preserve the pinned native layout.

Every affected resource stays behind a durable publication barrier until all required
participants resolve. All supported readers, including search, history, relationship
traversal, SDKs, and downloads, MUST honor the barrier. A read acquires a consistent read
permission/version before accessing canonical data; merely checking an unlocked status
once and then reading during publication is insufficient. Reads wait within a bounded
deadline or report temporarily unavailable; they never report partial content as complete.
Downloads pin an authorized committed file version so subsequent chunks cannot switch
silently to another revision. Resource changes remain serialized until publication completes.

The guarantee is a single durable outcome and no acknowledged or supported-read partial
publication. It is not instantaneous visibility across databases to arbitrary external SQL
readers. Those readers and unmanaged writers are outside the active ownership contract.

## 6. Application-family handover

One active family means either legacy openBIS or the OpenMIS deployment, not one OpenMIS
process. Multiple API replicas and coordinator shards may operate inside the active family.

For either direction, the operator-controlled procedure MUST:

1. Stop admission of new writes and record a handover identity. Drain foreground work.
2. Stop and disable restart of outgoing AS/DSS/AFS mutators, dropboxes, scheduled jobs,
   ingestion tools, and other processes capable of changing the installation.
3. Resolve outgoing prepared transactions, filesystem journals, relevant queues, and
   in-flight file transfers. Record their empty/settled state; a timeout blocks handover.
4. Fence outgoing database credentials and connection paths, terminate and verify residual
   sessions, and remove outgoing writable storage access. Transfer no privileges while
   either database or storage fencing is incomplete.
5. Verify the pinned database schema and storage manifest and completed-operation boundaries. Enable
   incoming roles and writable mounts only for the receiving family, then admit traffic.
6. On legacy → OpenMIS return, invalidate/rebuild derived search state before claiming
   complete search results. Canonical identifier reads may be available earlier.

An interrupted handover stays write-disabled until its evidence is re-established.
Reversing a partially completed handover is another verified transition, not an automatic
rollback of already committed research data. Test accidental legacy restart after takeover
and stale OpenMIS restart after handback: both must fail to write.

## 7. Acceptance matrix

Run all cases for the initial openBIS 7.0.0 candidate. Capture native before/after
observations and exact fixture/adapter identities; acceptance labels are not test results.

The T054 checkpoint may qualify only the implemented US1 record slice. Its local
profile MUST explicitly select `qualification_scope: core_records`, advertise only
`native.records`, and require separate `US1-C01`, `US1-C02`, `US1-C03`, `US1-C04`,
`US1-C14`, `US1-C15`, and `US1-C16` receipts. These cover record reads/mutations,
existing-file reads, native authorization and the ownership cycle. In particular,
`US1-C03` does not claim metadata-model changes, and existing-file reads do not claim
C05 file mutations. Scoped receipts MUST NOT substitute for the full C01–C16 matrix,
C17 source review, later recovery/client acceptance, or T150 certification. Omitting
the scope retains the full matrix requirement. A partial observation or test-harness
setup is not a passing receipt or an ownership activation proof.

| Case | Required observable result |
| --- | --- |
| C01 Read-only inspection | No persistent changes; exact supported profile or actionable rejection |
| C02 Bidirectional round trip | openBIS → OpenMIS → openBIS → OpenMIS preserves all inventoried semantics |
| C03 Native mutations | Create/update/link/delete/restore and model changes retain native history and IDs |
| C04 Authorization | Allowed/denied matrix matches, including revocation, project settings and internal types |
| C05 DSS/AFS storage | Immutable bytes stay immutable; mutable files, snapshots/trash and availability match |
| C06 Crash before prepare | No visible partial mutation; fenced recovery safely terminates the operation |
| C07 Crash after one/all prepares | All participants follow one durable decision; no unresolved success response |
| C08 Crash after decision or partial resolution | Recovery completes COMMIT without repeating business effects |
| C09 Duplicate request on another replica | Same outcome/identity; conflicting intent with same key is rejected |
| C10 Expired lease with old process alive | Old database sessions/write access are fenced before takeover |
| C11 Failed fence or inaccessible participant | No ownership transfer; affected operations remain unavailable |
| C12 Read during partial publication | No mixed record/file versions or false successful download |
| C13 Capacity exhaustion | Bounded backpressure; no unbounded prepared work or fallback dual writes |
| C14 Interrupted/reversed handover | Neither family gains overlapping write access; journals remain recoverable |
| C15 Legacy restart and external mutators | Outgoing writers fail database and filesystem writes after fencing |
| C16 Release artifact/runtime/database schema/storage mismatch, or contradictory known source provenance | Profile rejected without migration, normalization or data loss; an unknown source commit alone is not a mismatch |
| C17 Source review | Unapproved, stale or wrong-authority metadata model changes cannot reach native writes |

Passing requires zero lost acknowledged mutations, duplicate successful effects,
unexplained database schema changes, silently bypassed rules, or unresolved participant states.
Performance measurements must include coordinator and publication costs; benchmark shortcuts
that omit compatibility, access checks, or recovery durability do not satisfy the plan.
