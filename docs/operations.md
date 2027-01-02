# Installation operations

OpenMIS has scoped native, browser, desktop and SDK acceptance evidence, but **no
final certified production profile**. The [standalone path](server-configuration.md#standalone-first-launch)
can create a new installation and enable space creation. The native
`openmis-server` deployment runs read-only services and the search projector.
It rejects write admission. The native acceptance harness separately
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

## Standalone recovery

Save the installation ID from `storage.state_root/installation.json` off host.
Back up both databases and the two matching rows of
`openmis_bootstrap.reservation` in the maintenance database at a consistent,
quiescent point. Preserve roles, grants, the cluster identity and the binding.
Test restoration on an isolated copy. A new cluster identifier requires a
separate migration procedure. This launcher cannot rebind a backup to a
different cluster. Never edit markers, drop databases or clear reservations to
force a launch.

* On `initialization_busy` or `not_ready`, wait for the other server, then
  retry. For a database connection failure inspect service availability,
  TLS, authentication and permissions before retrying.
* For an interrupted first launch, inspect both reserved targets and the
  committed phase using the setup role. Retry the same unbound server with
  both runtime credentials, maintenance login and both owner credentials.
  Keep creation authority through research creation. Once both markers are
  present a retry can finish verification and publication without CREATEDB.
* On `inspection_required`, `unexpected_store` or `reservation_conflict`,
  stop setup. Compare owners, pair bindings, phases, versions, migration
  checksums and privileges against the [recovery table](../specs/002-standalone-startup/contracts/startup.md#recovery-decisions).
  A creation intent or an unmarked database cannot prove ownership. Preserve
  the targets and investigate the interrupted operation with the DBA.
* On `restore_required`, stop all services and restore the missing installation
  from consistent backups. For an ID mismatch verify the configuration and
  original binding before reconnecting. A replacement host uses the saved
  `standalone.expected_installation_id` and runtime credentials alone.
  A completed pair without a published local file also needs that pin.

## Standalone enrollment and saves

Use [standalone first launch](server-configuration.md#standalone-first-launch).
If you know the initial administrator, configure the provider file, administrator
and optional writer **before the first launch**. Otherwise start without those
settings and use the offline procedure below. Put these entries in the existing
`[standalone]` section of the example and add a single `[auth]` section.

```toml
admin_provider = "lab"
admin_subject = "exact-subject-from-provider"
writer_role = "om_writer"

[auth]
providers_file = "providers.toml"
```

For example, use the following shape for an OIDC provider. Replace the
origin, issuer, client and registered redirect URI with the site's settings.
The client secret belongs in the API's secret environment.

```toml
origin = "https://research.example"
[[providers]]
id = "lab"
label = "Lab"
kind = "oidc"
endpoint = "https://identity.example"
client_id = "openmis"
client_secret_env = "LAB_OIDC_SECRET"
redirect_uri = "https://research.example/callback"
```

A verified OIDC subject or LDAP identity must match the enrollment exactly.
Omit native username bindings and project settings. There is no default
password. The first grant is distinct from the permanent enrollment record.
Revoking the grant ends protected access. Restarting or repeating enrollment
cannot restore it. A site enrolled without a writer stays read-only in this
version.

For **offline enrollment** stop every API and worker, configure the mapping
and set `standalone.expected_installation_id` to the saved ID. Keep
`installation.write_admission = false`. Use both runtime URL variables
and only `OPENMIS_RESEARCH_OWNER_URL` from the privileged setup environment.
Run the command once on the installation host.

```sh
openmis-server standalone enroll-admin --config /absolute/path/site.toml
```

The command acquires exclusive maintenance access. It refuses live processes,
a conflicting ID, an existing enrollment, unresolved work or a fence. It
creates no session. Remove the owner secret when the command succeeds.

For saves, create the restricted PostgreSQL LOGIN role before enrollment.
Give it no memberships, ownership or administrative privileges. Enrollment
grants schema usage, read access and insertion into the space table. Only
the worker receives `OPENMIS_WORKER_DATABASE_URL` for that login and the
research database. Supply the two runtime URLs to both processes. Configure
the same `worker.max_running_jobs` on all workers. Reserve at least this many
PostgreSQL prepared transactions for OpenMIS in addition to other cluster
users. The server never changes PostgreSQL settings.

Set `installation.write_admission = true` on the API and worker and restart
them with the same site file. The API can start first. The worker must
verify the installation, grants, prepare capacity, inventory and coordinator
before the API advertises creation. Use `GET /api/v1/capabilities` with an
authenticated session to check `write_mode` and `operations`. The worker runs
with `openmis-server worker --config /absolute/path/site.toml`.

If a worker dies with unfinished work, keep the installation closed. Inspect
the job claim, participant records, decision and prepared transactions.
Never clear a claim manually or commit a prepared transaction by hand.
Follow [writer fencing](writer-fencing.md#standalone-spaces) and
[decision recovery](mutation-coordinator.md). A completed fence leaves
admission blocked. Recovery in this increment uses the operator library.
There is no automatic writer replacement or public recovery command.

For upgrades stop writes, quiesce all processes and take a consistent backup.
This version recognizes the standalone baseline only. A migration mismatch
or newer schema requires inspection and a compatible executable. Never run
openBIS migrations or handover against these stores.
