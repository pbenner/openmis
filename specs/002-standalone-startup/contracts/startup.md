# Startup contract

The commands remain `openmis-server config check --config FILE`,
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
| `standalone.bootstrap_url_env` | Secret variable name for a dedicated maintenance connection on that cluster. A first launch with missing targets needs this explicit creation authority. |
| `standalone.owner_url_env`, `standalone.control_owner_url_env` | Secret variable names for the separate target migration connections. Use only in the server's verified setup phase. |
| `standalone.writer_role`, `worker.mutation_url_env` | Name of the restricted research writer granted access during setup and its worker-only credential source. The API never reads this credential. |
| `auth.providers_file` | Optional [provider configuration](../../../docs/server-configuration.md#authentication-provider-configuration). Standalone uses provider verification without native project settings or username bindings. |
| `standalone.admin_provider`, `standalone.admin_subject` | Optional first-install grant bound to an existing configured provider and exact verified subject. Omission leaves protected operations inaccessible. |
| `installation.write_admission` | Defaults to false. Enabling standalone writes requires the verified standalone store, configured administrator, writer and coordinator checks. Legacy restrictions remain unchanged. |
| `storage.*` | Resolve explicit standalone-owned roots against the selected configuration. No legacy mount is necessary. A committed root for native storage is inapplicable. |

Use the same dotted keys for `--set` and the existing documented environment
override mapping. Define new mappings explicitly with configuration tests.
All connection settings identify sources of secrets. Reject mixed native
settings and standalone targets, overlapping roots, disallowed names, ambiguous
or conflicting connection targets and overrides. Validate before creation.
No hard-coded endpoint or implicit PostgreSQL credentials. `config check` only
validates settings and reports a redacted plan. No network, DDL, registration,
provider discovery or filesystem creation. The worker only validates and attaches.

The minimum read-only launch requires the maintenance and two migration
connections for setup, the two restricted runtime connections, the usual HTTP
settings and owned storage roots. It needs no writer credentials or provider
file. For a writable installation, provision the writer role and configure the
provider and administrator from the first launch. Verify the participant
inventory and prepared transaction capacity required by the
[mutation coordinator](../../../docs/mutation-coordinator.md) before opening
write admission. Missing write prerequisites must never trigger a privilege
upgrade or automatic PostgreSQL reconfiguration.

## First launch and reuse

1. Validate paths and the required configuration. Probe the actual targets
   using restricted roles. Distinguish PostgreSQL missing database
   [SQLSTATE 3D000](https://www.postgresql.org/docs/18/errcodes-appendix.html)
   from authentication, connection, timeout, TLS and permission errors. Only
   positive catalog evidence of absence on the selected cluster permits creation.
2. With both stores present and ready, compare both ownership markers, versions,
   identities, roles, peer bindings and installation state. Reuse unchanged with
   runtime secrets alone. Never execute initialization SQL on an unmarked database,
   even if it looks empty. If a ready installation has lost a store, require restore.
3. For creation use a dedicated maintenance session on the same maintenance
   database for all starters. Hold bounded [session advisory locks](https://www.postgresql.org/docs/18/explicit-locking.html#ADVISORY-LOCKS)
   for both target names in stable order. Recheck both targets and privileges
   while holding the locks. Use validated, quoted identifiers. The maintenance
   role may create databases owned by the designated migrators. It is not a
   superuser or the identity used to run migrations or serve traffic.
4. [CREATE DATABASE](https://www.postgresql.org/docs/18/sql-createdatabase.html)
   cannot run inside a transaction. Use a clean PostgreSQL template and persist
   the intended pair and installation identity in the new control store before
   provisioning research data. Reserve identities before adding application data.
   Use transactional, checksummed migrations within each owned target. Reuse the
   control migration role and runtime checks. Hold admission closed during setup.
5. On a crash, resume only from matching durable ownership and phase evidence
   under the same locks. An unmarked database left between creation and marking
   requires operator inspection. A concurrently created target or duplicate-name
   error requires a fresh inspection. Never drop, truncate, adopt, repair an
   unknown database or discard another installation's files. A ready local
   installation marker also prevents replacement if both stores disappear.
6. Verify grants and the runtime connection pair before publishing a ready
   registration. Record the local binding atomically in owned state. Close
   provisioning connections before opening HTTP or admitting jobs. Recheck
   on every startup. Workers may wait for a bounded interval or exit nonzero
   with a clear retry instruction. They must never provision.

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
