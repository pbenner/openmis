# Installation operations

OpenMIS has scoped native, browser, desktop and SDK acceptance evidence, but **no
final certified production profile**. The ordinary `openmis-server` executable runs
read-only services and the search projector; write admission is rejected and native
mutation handlers are not registered there. The native acceptance harness separately
assembles implemented mutation services inside physically fenced, disposable copies.
Do not deploy that harness as a production service. See [compatibility](compatibility.md)
and [implementation status](../specs/001-openmis-foundation/implementation-status.md).

## Read-only deployment

Use the locked [development instructions](development.md) and explicit settings in
[configuration.md](configuration.md). The [Compose example](../dev/compose.yml) defines
one API by default and an optional four-API topology with a projector worker. Its
startup evidence covers those read-only roles; Compose does not fence writers.

Select the exact release manifest and inspect native database/runtime/storage identities.
Provision the separate control database through explicit operator setup, apply all
shipped **control** migrations there and register the installation. Application startup
does not migrate or register it. Never apply OpenMIS migrations/indexes to native databases.

Configure an existing restricted native reader, separate control credentials, explicit
native and owned roots, optional prepared catalog/UI resources, and provider bindings
to existing native identities. Keep native stored references unchanged. Set up HTTPS
at the browser-facing origin and its exact provider redirect. Forwarded headers cannot
override the configured origin. With the installed binary:

```sh
openmis-server config check --config /ABS/private/server.toml
openmis-server serve --config /ABS/private/server.toml
openmis-server worker --config /ABS/private/server.toml
```

These are separate processes. `config check` additionally validates the configured
mutation secret even though ordinary startup does not use it for writes. Keep application
and resources read-only; state, staging, cache, temporary and optional log directories
are separately owned. SIGTERM/SIGINT initiates shutdown. Retain durable work and logs.

## Credentials and ownership

| Role | Boundary |
| --- | --- |
| API | Read-only native principal and scoped control access; no generation mutation or operator secrets. |
| Worker | Explicit queue/control and generation participant credentials when verified handlers are assembled. |
| Storage participant | Exact registered writable roots and journal capability; no broad host mount/runtime socket. |
| Recovery | Separate NOINHERIT identity with controlled access to retired transaction owners; unavailable to retired workers. |
| Installation operator | Local runtime/filesystem authority and private DBA inputs for retirement/activation; never public HTTP input. |
| Identity/review provider | Explicit secret sources, separate from database credentials; sign-in never implicitly provisions grants. |

Only one application family owns writes: Java openBIS or one OpenMIS generation.
Multiple OpenMIS instances share that generation. The tested fencing mechanism controls
the entire local container generation, database login paths and native writable mounts.
Unmanaged writers, unexpected privileged logins or overlapping mounts invalidate the proof.
See [writer-fencing.md](writer-fencing.md) for exact isolation checks.

## Handover

The local controller serializes these steps:

1. Close new admission, retain original retry identities and drain accepted work.
   Inventory operations, jobs, publication barriers, reservations and storage claims.
2. Verify and physically retire every immutable container ID. Disable outgoing database
   logins, remove alternate role paths and terminate live sessions. Preserve prepared
   transactions, journals and bytes.
3. Reinspect all native databases, storage bindings, queues, journals, pending transfers
   and unaccounted mutation principals. Unknown or unfinished work blocks transfer.
4. Collect fresh compatibility observations. Commit the new family/epoch and derived
   state invalidation only when every required proof succeeds.
5. Start the incoming family with fresh generation credentials and verified mounts.
   Rebuild search state after a Java turn before reporting it ready.

The local fixture command in [handover.md](handover.md) requires private operator settings
and `--fixture-only`. The public API requests draining and records status; it never runs
host commands or treats client-supplied evidence as physical proof. Restoring the previous
family after interruption requires fresh verification. A timeout, closed listener or
process-name check cannot prove the other family has stopped writing.

## Prepared work and file recovery

After a lost reply, inspect the existing operation and replay the **same key, body and
revision** when appropriate. HTTP acceptance and cancellation registration are not business
completion. See [operation status](operation-status.md) for receipt semantics.

After a crash, retain admission/publication barriers. Record installation, epoch,
operation/job and participant identities; collect durable control decisions, prepared
transactions and storage journals. A stale heartbeat cannot authorize another worker.
Physically fence the old generation first, then let the coordinator resolve its recorded
COMMIT or ABORT through registered participants. Never choose a prepared-transaction
outcome by guesswork or delete unknown work. Unavailable participants leave recovery pending.

For files, retain chunks, manifest/decision/resolution receipts, locks and before-images
until the participant verifies the recorded outcome. Verify committed bytes, metadata,
path-info/messages and publication together. Cancellation before the durable decision
requests abort and still requires cleanup; after COMMIT it cannot undo the mutation.
Do not delete journals/chunks to make settlement checks pass.

Completion requires terminal receipts, expected native effects, resolved participants,
released barriers and no unresolved prepared work. Before Java handback, repeat complete
settlement/fencing checks. See [coordinator](mutation-coordinator.md),
[publication](publication.md), [storage participant](storage-participant.md) and
[recovery fixtures](recovery-fixtures.md) for implemented protocols and fault evidence.

## Backup and restoration

No production restore drill has yet qualified a complete deployment. An isolated restore
rehearsal must preserve the following consistency boundary.

Close admission and settle work before capturing native main/messages/path-info databases,
committed DSS/AFS roots, the separate control database, operational state/staging journals,
identity/authority configuration and exact release/patch/runtime/storage manifests. Include
native pending-work locations. Capture databases and files from the same boundary. A
database-only backup cannot restore acknowledged file changes; a native-only backup omits
OpenMIS decisions and permanent retry identities. Keep secret backups access controlled.

If settlement fails, preserve the complete interrupted state and decisions for recovery;
do not call it a clean backup. Record snapshot identities/hashes, tool/runtime versions,
ownership epoch, prepared inventory, storage mappings and verification results separately.

Restore into an isolated environment inaccessible to outgoing writers. Restore the
coordinated native/control/file set and exact stored mount references without rewriting
references or enabling native logins to work around mismatches. Keep admission closed.
Validate artifacts, runtime, schemas, storage inventories, principals, decisions and
journals. Resolve recorded work only after verified fencing. Rotate/rebind deployment
secrets and invalidate restored sessions before exposure. Rebuild derived projections,
verify canonical records, file hashes and permanent retry behavior, then perform Java
readback through controlled handover. Record the drill before promoting the restored system.

## Monitoring and changes

Monitor queue depth/oldest age, pending operations, prepared-transaction age, recovery
failures, pool occupancy/waits, request latency/errors, process memory/CPU, storage
capacity/latency and stream buffers. `/api/v1/health` proves process liveness, not write
ownership or durability. Capability/operation responses expose narrower current status.
The [load runner](load-testing.md) observes fixtures; it is not a production monitoring agent.

Use stop/reconfigure/start for settings changes and full handover/fencing for changes to
ownership, credentials, roots or mounts. Upgrade control schemas only with the explicit
migration credential. Keep old evidence and backups. Pending human, performance, final
relocation and production assembly gates remain explicit in implementation status.
