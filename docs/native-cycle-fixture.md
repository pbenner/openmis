# Native ownership-cycle fixture

`tools/compatibility_fixture.py` prepares an isolated physical PostgreSQL copy and
copied native AS/DSS/AFS resources. The original fixture remains independent. Input
paths, the new output root, container prefix and native mount component are explicit;
existing destinations are rejected. Physical basebackup preserves the native catalog
without the expression changes introduced by a dump/reload across server versions.

Java workers receive only the inventoried runtime roots and their read-only launcher.
They have a read-only container root, no capabilities, no-new-privileges, private IPC,
and no automatic restart. The database mounts only its data and socket directories.
No Java worker receives operator credentials or PostgreSQL files. Separate restricted
database roles represent writer generations; retirement removes processes and
disables their role before any incoming writer is admitted. On a single-ID rootless
runtime, only the copied launcher's UID-zero guard is adapted: container UID zero
maps to the unprivileged host user. Service binaries remain checksum-identical.
The pinned DSS and AFS launchers require `DSS_HOME` and `AFS_HOME`; the fixture derives
both from its explicit native mount. A real restart verified that the launchers finish
and their persistent supervisors remain running. No host-specific path is embedded.

The current T054 read observation uses a separate publication test control database
after actual native worker retirement. That harness has no native mutation credential
or production activation receipt. Its temporary storage-binding setup is recorded
explicitly and restores blocked mode. It is not evidence that the full handover or
compatibility story has passed.

`tools/compatibility_oracle.py` records independent native API observations, including
actual DSS and AFS downloads. The internal `xtask compatibility-worker` records actual
Rust service results. Comparison helpers preserve ordered arrays, large integers,
null/empty distinctions, attribution and duplicate history intervals. Comparisons
round timestamps only to the native API's millisecond precision; preservation checks
hash complete native database rows, retaining microseconds and unexposed fields.
The native API omits shared-object placement history and the AFS root listing;
these documented presentation differences do not discard stored native information.

`tools/compatibility_preservation.py` separately inventories all native public tables,
sequence positions, history, schema fingerprints and committed files before and after
reads. Queries use read-only repeatable-read transactions and do not install database
objects. Output contains hashes and counts rather than raw credential-bearing rows.
Measurements and copied oracle sources are retained under the explicitly chosen
artifact roots. Preparation, partial observations and helper tests never produce a
compatibility certificate.

T054 also exercised real Rust creates for all five record kinds, generated identifiers,
updates, links, unlinking, trash/restore, idempotent retry and seven rejected mutations.
An actual controller retirement removed the Rust processes and disabled their SQL role;
a held descriptor could no longer write. Native Java then read all 28 records with
matching values, relationships, attribution and history. These measurements use an
explicitly scoped test control store and do not claim controller activation or production
qualification.

The subsequent Java edit exposed the pinned release's nullable-array history failure.
A separate Java-only reproduction confirmed it. The user-authorized local patch now
fixes that reader; all four native array API checks pass and the formerly failing
object history matches Rust. See
[the resolution and retained evidence](openbis-7.0.0-null-array-history.md).
Use the separately identified patched candidate and collect fresh observations.
T054 remains incomplete. The public story runner,
authorization/unsupported cases, repeated full cycles and US1 acceptance still need
completion. No passing core profile or full compatibility certificate has been issued.
