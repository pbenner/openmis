# Startup contract

The usual commands remain `openmis-server config check --config FILE`,
`openmis-server serve --config FILE` and `openmis-server worker --config FILE`.
The [foundation configuration rules](../../001-openmis-foundation/contracts/configuration.md)
apply to precedence, explicit paths, redaction and role separation. The following
options are planned and have no effect until implemented.

## Selection and inputs

| TOML key | Meaning |
| --- | --- |
| `installation.mode` | Select `standalone` for creation or reuse. Omission retains the current `openbis` path. Never retry one mode as the other. |
| `standalone.database_name`, `control.database_name` | Research and control database names on the configured PostgreSQL cluster. |
| `standalone.read_url_env`, `control.url_env` | Secret variable names for the restricted research reader and existing control runtime role. Check the actual role and target database names. |
| `standalone.maintenance_database`, `standalone.bootstrap_url_env` | The single existing maintenance database selected for this cluster and the secret source for its setup connection. All starters use the same authority during creation and recovery. |
| `standalone.expected_installation_id` | Exact ID saved from an existing installation. Supply on replacement hosts. This selects attachment only, including when setup secrets remain available. |
| `standalone.owner_url_env`, `standalone.control_owner_url_env` | Separate migration secret sources. The research owner also authorizes the optional offline enrollment command. |
| `standalone.writer_role`, `worker.mutation_url_env` | Restricted research writer named during first enrollment and its worker-only secret source. The API never reads the writer credential. |
| `auth.providers_file` | Optional [provider configuration](../../../docs/server-configuration.md#authentication-provider-configuration). Standalone uses provider verification without native project settings or username bindings. |
| `standalone.admin_provider`, `standalone.admin_subject` | Optional initial provider and subject mapping. Omission leaves protected operations inaccessible until [offline enrollment](#first-administrator). |
| `installation.write_admission` | Defaults to false. Enabling standalone writes requires the verified standalone store, configured administrator, writer and coordinator checks. Legacy restrictions remain unchanged. |
| `storage.*` | Resolve explicit standalone-owned roots against the selected configuration. No legacy mount is necessary. A committed root for native storage is inapplicable. |

Use the same dotted keys for `--set` and the existing documented environment
override mapping. Define new mappings explicitly with configuration tests.
All connection settings identify sources of secrets. Reject mixed native
settings and standalone targets, overlapping roots, disallowed names, ambiguous
or conflicting connection targets and overrides. Validate before creation.
No hard-coded endpoint or implicit PostgreSQL credentials. `config check` only
validates settings and reports a redacted plan. No network, DDL, registration,
provider discovery or filesystem creation. Workers can attach to ready
databases and perform authorized work, but cannot provision stores or grants.

The minimum launch needs the two runtime connections, HTTP settings and owned
storage roots, plus setup credentials for the initial launch. A site may start
without a provider, administrator or writer. To enable writes later, see
[first administrator](#first-administrator) and [writer admission](#writer-admission).
No startup path elevates a role to database administrator or changes PostgreSQL settings.

## First launch and reuse

1. Validate settings, roots, any existing local binding and expected ID before
   any mutation. Check the actual cluster, roles and both targets. Distinguish
   [missing database (SQLSTATE 3D000)](https://www.postgresql.org/docs/18/errcodes-appendix.html)
   from authentication, network, TLS, timeout and permission errors. A failed
   connection alone never proves absence. Verify setup connection targets and
   roles against the maintenance catalog before DDL. Reject mixed clusters.
2. With a matching local binding or expected ID, use only restricted runtime
   credentials. Check both ready markers, grant and owner identities, checksums,
   peer bindings, installation ID and cluster identity before serving. A missing
   store requires restore. A fresh host attaching to a ready pair supplies the
   saved ID. A concurrent setup process that already entered setup before the
   pair became ready may use its matching locked reservation to finish attaching.
3. Only an unbound `serve` with explicit setup authority can start provisioning.
   Use one maintenance session for bounded [session advisory locks](https://www.postgresql.org/docs/18/explicit-locking.html#ADVISORY-LOCKS)
   on both target names in stable order. Reinspect under lock. All starters
   use the same maintenance database because [advisory locks are database-local](https://www.postgresql.org/docs/18/view-pg-locks.html).
   Before creating anything, reject unsafe paths, existing unowned targets,
   unauthorized roles, conflicting reservations and wrong bindings.
   Matching incomplete work follows the recovery table.
4. In the **existing maintenance database**, automatically create the private
   `openmis_bootstrap` schema on first use. Serialize schema creation, verify
   owner, schema version and grants, and reject foreign objects or unexpected
   definitions. Limit writes to the designated setup role. Reserve both names
   and one generated ID transactionally before either database is created.
   The [reservation](../data-model.md) contains no secrets or research data.
   Back it up independently. Never automatically release a name or reconstruct
   a missing reservation from a partial pair.
5. Commit each creation intent before [CREATE DATABASE](https://www.postgresql.org/docs/18/sql-createdatabase.html)
   outside a transaction. Quote validated names and use a clean template.
   Only the successful creator may initialize a newly created unmarked target.
   Verify its owner, run `control::initialize` on control and persist the pair
   binding there before creating research. Establish the matching research
   marker, apply transactional checksummed migrations and verify runtime grants.
   Keep admission closed. Losing a lock session stops further mutations.
6. Seal the reservation before publishing research ready, then control ready
   last. Verify both with runtime credentials. Atomically create
   `installation.json` under `storage.state_root` with the installation ID,
   cluster identity and both names. Compare any existing binding and refuse
   to overwrite a conflict. Close setup
   connections before binding HTTP. Save the ID outside the host for replacements.
   A worker can wait for a bounded interval or exit with a retry instruction.
   It never provisions, updates the binding or reads setup secrets.

## Recovery decisions

**R** means both restricted runtime credentials. **M** is the maintenance
session with access to the private reservation and locks. **O** means the two
separate owner credentials for schema and grant verification and completion.
For absent targets validate credentials against the selected cluster and
confirm intended names and ownership before opening the new target connections.
**C** denotes creation authority on M, including `CREATEDB` and the ability
to [assign the designated owners](https://www.postgresql.org/docs/18/sql-createdatabase.html).
The first installation also needs [schema creation permission](https://www.postgresql.org/docs/18/sql-createschema.html)
in the maintenance database. No role requires superuser privileges. Only
setup reads M and O together. Offline enrollment has the narrower rule below.

Apply refusal rules first. For all mutable rows, retain both name locks,
recheck the configuration and evidence before advancing, and require the
credentials for the remaining work before mutation. Missing authority fails
with the role and phase, preserving progress. Each store marker must match
the reservation, owner, kind, peer and verified migration history.

| Observed state | Credentials | Permitted action |
| --- | --- | --- |
| Local binding or expected ID conflicts, a bound store is missing, or a previously bound name has disappeared | R, plus M only for an unbound setup probe | Stop. Correct the conflicting configuration or restore missing data. Never create a substitute. |
| Ready pair with matching local binding or expected ID | R | Attach unchanged. No maintenance access, owner secrets or migrations. |
| Both targets absent, no binding, no pin and neither name reserved | R + M + O + C | Validate the entire plan, reserve the pair, then begin control creation. |
| `reserved` with neither target present | R + M + O + C | Record `creating_control` and create control once. |
| `creating_control` with a verified control marker and research absent | R + M + O + C | Advance to `control_bound`. |
| `control_bound` with matching control and absent research | R + M + O + C | Record `creating_research` and create research once. |
| `creating_research` with both matching markers | R + M + O | Advance to `pair_bound`. No further database creation. |
| `pair_bound` with both initializing | R + M + O | Complete only proven pending migrations and grants. Verify runtime access, then seal. |
| `sealed` with both initializing or only research ready | R + M + O | Finish remaining ready publications in order. Never rerun completed migrations or grants. |
| `sealed` with both ready during an already-started setup | R + M | Verify the reservation, attach and save the local binding. |
| Ready pair found on entry with no binding or expected ID | R | Stop. Obtain the ID from the saved deployment record or have the operator verify it against the sealed reservation. Retry with that pin, including after a crash before local binding. |
| Missing or unmarked target after an interrupted creation attempt, unexplained objects, mismatched evidence or any other combination | Inspection only | Stop for operator inspection. Never adopt, drop, truncate or automatically repair. |

On duplicate creation or contention, discard stale observations and classify
again under the same locks. Never infer ownership from a name alone. An
operator recovering an entire lost cluster must restore the reservation and
both stores from a consistent backup and supply the saved ID. Replacement
hosts receive runtime secrets and that ID. Do not distribute first-install
credentials as ordinary replica configuration.

## First administrator

At creation, bind the configured provider ID and exact subject, if supplied,
in the research store. Keep an immutable enrollment record separate from the
revocable grant. With no mapping the site stays closed to protected requests.
Name the restricted writer at enrollment if the site will accept saves.
Omitting the writer leaves this increment read-only. Report that consequence
in `config check` and the enrollment result. Do not silently add writer grants
on restart. Incomplete mappings or write settings fail before any mutation.
Adding a mapping to a subsequent `serve` never creates a grant. Report
`enrollment_required` for a new mapping and reject conflicting mappings.

For a site created without a mapping, stop the API and workers. Configure the
provider, subject, expected installation ID and, if writes are planned, the
restricted writer role. Keep `installation.write_admission=false`. Run the
local command once from the installed executable.

```sh
openmis-server standalone enroll-admin --config "$CONFIG"
```

Require R and the research owner credential, validate the ready pair and
expected ID, and acquire exclusive maintenance access to the installation.
Running standalone servers and workers hold shared session locks on control
for their lifetimes and stop serving if the session is lost. Refuse enrollment
if any is active, admission is open,
the installation is fenced or unresolved work exists. Recheck under lock.
Validate the configured provider, check the writer role if supplied and
commit the enrollment record, initial grant and any restricted writer grants
in one research transaction. Return a redacted success or nonzero rejection.
Concurrent attempts yield at most one grant. Reject repeat enrollment even
after revocation. A failed transaction leaves no grant or enrollment record.
Only a login verified by the selected provider for that exact subject uses
the grant. The command creates no session and exposes no HTTP setup route.

## Writer admission

1. Register a **new standalone** installation with `active_family=openmis`,
   `epoch=1`, `mode=read_only` and explicit `admission_open=false`. Identify
   the standalone schema in the installation descriptor. Its `database_versions`
   maps only the research database name to its schema version. The control
   database records operations and is excluded from that inventory. No native release,
   handover or test bypass is valid. Reattachment must preserve the existing
   epoch, decisions and any block or fence.
2. The API requires both its write setting and current verified worker admission
   before advertising saves or queuing new work. Only a worker with writes
   configured and an active administrator can activate the initial writer.
   Verify the ready pair, enrolled writer role, login restrictions, cluster,
   database, writer generation and absence of a pending fence. Supply exactly
   one research participant and an empty verified storage inventory for spaces.
   Use the installation-wide `worker.max_running_jobs` as the prepare budget
   for one database participant per job. Check that PostgreSQL supports the
   budget and [reserve capacity per operation](../../../crates/coordination/src/participant.rs#L201).
   Reject insufficient capacity or mismatched inventory before accepting work.
3. Serialize activation on the installation row. For an eligible first writer,
   set `mode=enabled` while keeping `admission_open=false`. This satisfies
   [the ownership check](../../../crates/coordination/src/operation.rs#L270)
   before [opening the coordinator](../../../crates/coordination/src/coordinator.rs#L285).
   Open admission only after coordinator startup succeeds and a conditional
   control transaction rechecks the ID, epoch, mode, verified worker and fence.
   If interrupted while closed, revalidate from the beginning. An admission
   flag alone never proves a live worker. Each activated worker holds a
   shared control session lock keyed by installation and epoch, distinct
   from the enrollment lock. Verify a live holder for the current generation
   when advertising saves and accepting new work. Effective admission closes
   on loss of the last holder even if a process died with the flag still set.
4. Recheck authorization and generation before dispatch and preparation.
   A queue entry alone cannot yield HTTP 202. Return the original operation
   only after its durable link exists. Preserve the [retry contract](../../001-openmis-foundation/contracts/api-semantics.md#durable-mutations-and-retries).
   On failure, stop new admission and preserve unresolved decisions and claims.
   Clean restarts revalidate the existing generation. Never reopen a blocked
   installation or use a timeout, lease loss or restart to advance the epoch.
   Expired claims require [physical fencing](../../../docs/writer-fencing.md)
   before takeover. Follow [coordinator recovery](../../../docs/mutation-coordinator.md)
   to resolve and publish the existing decision without reapplying a save.

### Writer failure tests

Use the installed API and worker with independent SQL observations. Control
interruption points from the disposable harness, never through a public route.

| Injected condition | Required evidence |
| --- | --- |
| Zero or insufficient prepare capacity, wrong writer, missing or extra participant, or failed coordinator open | No effective admission, advertised creation, accepted operation, prepared work or space. Verify normal startup after correction without changing the epoch. |
| Stale generation, pending fence or lost worker registration | No new accepted request. Invalidate stale dispatch and prevent automatic takeover. A queued request without an operation link never returns 202. |
| Lease loss or worker termination after claim and before prepare | No second writer before verified fencing. Resolve any accepted intent under its existing ID. An abort leaves zero spaces. |
| Worker termination after prepare before a decision, then separately after durable commit before publication | Preserve the pending outcome until verified recovery. Resolve undecided work by the existing recovery rules. A commit publishes exactly one space and one original result even after replay. |

For each case inspect the API response, control admission, epoch, claims,
operation and decision, prepared transactions and attributed research rows
before and after recovery. No abandoned claim, prepared work or duplicate
effect may remain after successful resolution.

## Observable outcomes

Only a verified installation may bind the API listener. `GET /api/v1/health`
returns the existing success representation. Authentication remains required
for capabilities, entity and operation routes. Differentiate invalid settings,
unreachable service, permission denial, busy initialization, unexpected store,
unsupported version and recovery required through stable diagnostics and a
nonzero process exit. Include the failing phase and safe operator action.
Never print connection URLs, secrets, subjects, SQL payloads or private paths.
Keep the [existing error, session and idempotency contracts](../../001-openmis-foundation/contracts/api-semantics.md).
An unavailable openBIS installation never becomes an empty standalone workspace.
