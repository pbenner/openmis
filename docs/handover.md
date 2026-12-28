# Verified application handover

OpenMIS and openBIS alternate ownership of an installation. The public handover
request closes OpenMIS admission and creates a durable record. It does not execute
host commands, enable a database login, or accept submitted evidence as proof.
Only the local installation controller can activate the next generation.

Migration `0013_handover.sql` belongs exclusively to the separate control database.
Runtime startup never applies it to a native database. Upgrade the control store
with the explicit migration credential before starting an updated runtime.

## Draining and physical retirement

Admission and ownership are separate. During draining, accepted operations and
valid queued-job claims can finish under their existing epoch. New jobs and direct
operations are rejected. Retries still return their permanent receipt. Claim
identity, lease, epoch and request digest are checked before validation and again
when attaching the operation.

The operator controller locks the installation against competing handover or
same-family recovery controllers. It requires settled operations, jobs, publication
barriers, resource reservations and storage claims before blocking all further
OpenMIS effects. The configured inventory must cover all three native databases,
every mutation/storage container, native queue/journal/transfer paths, and registered
OpenMIS storage bindings. Initial legacy adoption verifies an isolated generation
labelled epoch 1; it grants no OpenMIS ownership.

Physical verification uses the [existing fencing drivers](writer-fencing.md):

- Inspect the complete generation and its process isolation before retirement.
  Inspect the rest of the local runtime for overlapping writable mounts, including
  stopped containers that could be restarted.
- Kill and remove immutable container IDs. This closes inherited descriptors and
  prevents the retired generation from being restarted.
- Disable outgoing database logins, remove alternate role paths, terminate their
  existing sessions, and preserve prepared transactions.
- Check every database for prepared/live transactions and unaccounted mutation
  principals. Privileged logins other than the explicit operator/recovery roles
  block transfer even without direct `CONNECT` permission. Remaining logins with
  native write, sequence, schema, or potentially mutating routine privileges also
  block transfer. The deployment must restrict database access accordingly.

This profile assumes that the installation operator controls the container runtime,
credentials and host filesystem grants. It does not certify external unmanaged
writers or an installation whose data roots are available through other host grants.
The original reference deployment is not automatically an enrolled generation.

## Settlement checks

All checks run after retirement and are repeated before activation. Pending work
is retained and reported; handover never resolves a transaction, acknowledges a
message, deletes a journal, or drains a file transfer by discarding its contents.

Native journal/transfer paths accept empty directory trees. The pinned 7.0.0 DSS
command queue uses its verified 12-byte header offsets to distinguish pending work
from retained consumed records. An unknown encoding or adjacent replacement/backup
file blocks transfer. Stored command objects are never deserialized or executed. A message consumer behind its queue, or with an unknown
position, blocks transfer. Retained notifications without consumers are not treated
as unfinished jobs merely because `consumption_timestamp` is null.

OpenMIS journals are inspected against durable participant intents and decisions.
Completed manifest/decision/resolution receipts, unlocked lease files and matching
retained before-images are valid evidence. Unknown journal entries, unbound staged
uploads, unresolved participants, conflicting receipts or held locks block transfer.
Directory traversal uses anchored descriptors and rejects links or mount changes.

Activation recollects the native catalog and reevaluates the selected compatibility
profile. Artifact/runtime/storage observations come from the trusted local collector;
public clients cannot supply them as verified observations. The candidate checked-in
profile remains incomplete until its acceptance receipts exist.

## Interruption, reversal and derived data

The controller persists isolation checks before changing processes. After a lost
response or restart, it checks that the same runtime and immutable container IDs
are still retired, and repeats SQL fencing and settlement. A persisted success flag
does not substitute for a fresh observation. Incomplete transfer leaves admission
closed and the installation blocked.

An abort never automatically restores writes. A new request to restore the previous
family supersedes the blocked attempt and requires fresh physical verification.
Only isolation preflight identities carry into the new record; SQL-fence, settlement
and assessment results do not. If no physical retirement began, already accepted
OpenMIS work may resume draining under its existing epoch; admission remains closed.
After separately verified same-family recovery, a fresh request can use the recovered
epoch and inventory. Completed and superseded records remain immutable.

The ownership epoch advances only in the final control transaction. The target
family, mode, completed handover and derived-state invalidation change together.
Both entering and leaving a legacy turn invalidate derived search state and advance
publication versions. OpenMIS must rebuild its search state before treating it as
current. Enabling or launching an incoming application uses fresh generation
credentials after this transaction; a retired credential/container is never reused.

## Local fixture command

```bash
cargo run --locked -p xtask -- handover \
  --target openbis-7.0.0 --to openmis --fixture-only \
  --operator-config /absolute/private/handover.json
```

Use `--to legacy` for openBIS. Configuration and credential inputs must be bounded
regular files with mode 0600 or stricter. Input paths resolve relative to the
configuration file, independently of the working directory. Reports use a new file
and preserve previous evidence. The configuration has these fields:

| Field | Meaning |
| --- | --- |
| `physical` | Existing fence configuration: installation, outgoing epoch, private control/database URL files, worker IDs/roots, engine/environment, bounded timeout, new report path. |
| `databases` | Map `main`, `messages`, `pathinfo` to the corresponding configured resource names. |
| `drains` | Resource, kind (`journal`, `queue`, `transfer`), explicit path and `native_command_queue` flag for each native pending-work location. |
| `compatibility_report_id` | Assessment reference associated with this request; the reference alone is not approval. |
| `handover_id` | Existing transfer to resume, or null to create a request. |
| `action` | `retire`, `verify`, or `activate`. |
| `profile`, `observation` | Local compatibility profile and collector observation files. |

The command reports the actual persisted transition, not a C14/C15 acceptance
certificate. Full native application roundtrips and release acceptance remain
separate scenario work.

## Verification

`handover` tests durable admission, replay, revisions and unverified evidence notes.
The `coordinator` suite includes a queued job that completes during draining and
checks retained journal evidence. `handover_physical` uses disposable native database
copies, isolated descriptor-holding containers, deliberate pending work, an extra
writer and an overlapping stopped container. It checks interruption, fresh reversal,
both transfer directions, search invalidation and the CLI from another directory.
Its positive assessment receipts are synthetic policy inputs confined to the fixture;
they do not certify the copied schema or the product.

The physical suite requires explicit control/participant/native fixture environment
variables plus absolute `OPENMIS_FIXTURE_CONFIG`, `OPENMIS_FENCING_PROBE`,
`OPENMIS_HANDOVER_CLI` and `OPENMIS_FENCING_OUTPUT_DIR` paths. Build the probe and
`xtask` first. Missing dependencies fail the test instead of skipping it.
