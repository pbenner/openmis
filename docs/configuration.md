# Configuration reference

This inventory describes the current executable and its separately configured clients.
The native deployment remains read-only. Standalone installations can enable
coordinated space creation after enrollment and worker activation. See [operations](operations.md)
and [compatibility](compatibility.md) before choosing a deployment.

## Resolution and sources

`openmis-server config check`, `serve`, and `worker` use the same typed loader.
Select TOML with `--config PATH`; repeat `--set section.key=value` for explicit
settings. Precedence is **options > documented environment > selected file > defaults**.
Unknown keys and malformed provided values fail. Even a lower-priority source must
have a valid type; invalid input never silently falls back. Effective diagnostics
include each setting's source and resolved base, while omitting credential values.

For **every setting in the table**, the TOML key and `--set` key are the displayed
dotted name. Its environment name is `OPENMIS_` plus the uppercased name with dots
replaced by underscores, for example `OPENMIS_WORKER_MAX_PENDING_JOBS`.
None of these table values is itself a credential. Paths, endpoint names and identity
bindings may still reveal deployment information; treat diagnostic files accordingly.
The configured database/provider secret-source variables hold sensitive values.

A relative `--config` is resolved once by the entry point. All relative path settings,
including option/environment overrides, use that file's directory. Without a selected
file, relative paths require an explicit absolute `--base`; absolute paths need none.
Libraries receive resolved paths and do not search the working directory. Settings
are immutable during a process lifetime; use stop/reconfigure/start, with the ownership
procedure below for storage or writer changes.

## Standalone mode

Use [the standalone example](../dev/openmis.standalone.toml). The same
precedence and file-relative paths apply to every process, including
`standalone enroll-admin`. Values in URL settings name environment variables.
Choose distinct PostgreSQL login names and distinct secret sources. Database
names are ASCII identifiers of at most 63 bytes. Both stores must be on the
same cluster, separate from the selected maintenance database and templates.
Use one explicit host, port, user and database per URL. For Unix sockets use
a single absolute `host` query parameter with an empty host or `localhost`.
Additional query parameters are restricted to TLS settings and application name.
Never put passwords in TOML or command-line overrides.

| Key | When to set it |
| --- | --- |
| `installation.mode` | Defaults to `openbis`. Set `standalone` explicitly for an independent site. |
| `standalone.database_name`, `standalone.read_url_env` | Required research store and reader. Pair with `control.database_name` and `control.url_env`. |
| `standalone.maintenance_database`, `standalone.bootstrap_url_env` | Required for first launch and setup recovery. Every starter must use the same maintenance database. |
| `standalone.owner_url_env`, `standalone.control_owner_url_env` | Research and control migration owners during setup. Only the research owner is needed for offline enrollment. |
| `standalone.expected_installation_id` | Pin a replacement host or offline enrollment to the original ID. A pin prohibits creation. |
| `standalone.admin_provider`, `standalone.admin_subject` | Supply together with `auth.providers_file` for one-time enrollment. Keep the mapping unchanged. |
| `standalone.writer_role` | Optional restricted login named at enrollment. Omission leaves this installation read-only. |

Standalone uses the shared HTTP, worker and resource settings below. Supply
distinct state, cache, temporary and staging roots. Each must be an owned
directory or a safe path where the server can create one. Log storage is
optional. Keep configuration, static assets and provider files outside those
roots. Omit native profiles, manifest, legacy connections, search settings,
committed storage and catalog paths. Provider files omit native project
authorization and username bindings. [Enrollment and activation](operations.md#standalone-enrollment-and-saves)
describe when individual secrets are needed.

## Server and worker settings

Integers are positive unless stated otherwise. Sizes are bytes; durations use the
units in the setting name. “Required/optional” without a default is resolved as stated
in the final column. The owner is the setting's first component.

| Setting | Type | Default | Validation and meaning |
| --- | --- | --- | --- |
| `search.batch_size` | integer | `32` | Projection batch, 1–256. |
| `search.lease_seconds` | integer | `120` | Projection lease, 1–300; at least three search deadlines. |
| `search.poll_interval_ms` | integer | `1000` | Projection polling, 1–60000 ms. |
| `search.max_scan` | integer | `8192` | Candidate scan bound, 201–65536. |
| `search.max_native_bytes` | integer | `8388608` | Native response budget, 1024–67108864 bytes. |
| `search.max_response_bytes` | integer | `8388608` | Search response budget, 1024–8388608 bytes. |
| `search.deadline_seconds` | integer | `30` | Search deadline, 1–60 s. |
| `installation.profile_id` | text | Required/optional | Required in native mode, which accepts `openbis-7.0.0`. This is not a certification claim. |
| `installation.manifest` | text | Required/optional | Native mode requires a readable release manifest. |
| `installation.write_admission` | boolean | `false` | Native startup rejects `true`. Standalone requires an enrolled writer and live admission for saves. |
| `http.bind` | text | Required/optional | Required IP socket address; port 0 selects an ephemeral listener. |
| `http.active_requests` | integer | `128` | Concurrent request bound, 1–65536. |
| `http.file_streams` | integer | `16` | 1–4096 and no greater than active requests. |
| `http.request_timeout_seconds` | integer | `30` | 1–3600 s. |
| `http.max_request_bytes` | integer | `16777216` | 1–1073741824 bytes. |
| `legacy.read_url_env` | text | `OPENMIS_LEGACY_READ_DATABASE_URL` | Name of sensitive reader URL source; value is not the credential. |
| `legacy.max_connections` | integer | `12` | Native reader pool, 1–1024. |
| `control.url_env` | text | `OPENMIS_CONTROL_DATABASE_URL` | Name of sensitive control URL source. |
| `control.database_name` | text | Required/optional | Required; must match URL and initialized control-store identity. |
| `control.max_connections` | integer | `8` | Control pool, 1–1024. |
| `worker.mutation_url_env` | text | `OPENMIS_WORKER_DATABASE_URL` | Name of sensitive mutation URL source; not loaded by `serve`. |
| `worker.max_connections` | integer | `8` | 1–1024. Standalone uses this limit for the research pool and each writer pool. |
| `worker.max_concurrent_jobs` | integer | `8` | Local dispatch slots, 1–64. |
| `worker.max_pending_jobs` | integer | `1024` | Installation queue capacity, 1–1000000. |
| `worker.max_running_jobs` | integer | `64` | Installation running-job capacity, 1–4096. Standalone PostgreSQL writers support a prepare budget up to 1024. |
| `worker.lease_seconds` | integer | `30` | Job lease, 1–3600 s; expiry never authorizes unfenced takeover. |
| `worker.heartbeat_interval_seconds` | integer | `10` | 1–1200 s; must fit at least three times inside lease. |
| `worker.poll_interval_ms` | integer | `100` | 1–60000 ms. |
| `worker.max_job_seconds` | integer | `300` | 1–86400 s. |
| `worker.shutdown_grace_seconds` | integer | `30` | 1–3600 s; unresolved effects remain durable after timeout. |
| `storage.committed_root` | text | Required/optional | Native mode requires an existing root. Startup never creates it or probes it by writing. |
| `storage.state_root` | text | Required/optional | Required existing owned directory for durable operational files. |
| `storage.staging_root` | text | Required/optional | Required existing owned staging directory; retain unresolved participant data. |
| `storage.cache_root` | text | Required/optional | Required existing owned derived-data directory. |
| `storage.temporary_root` | text | Required/optional | Required existing owned temporary directory. |
| `storage.log_root` | text | Required/optional | Optional existing owned directory; absent uses stderr. |
| `storage.chunk_bytes` | integer | `8388608` | Wire protocol requires exactly 8388608; cannot exceed payload budget. |
| `storage.max_payload_buffer_bytes` | integer | `16777216` | 1–2147483648 bytes and at least chunk size; configured budget is not measured transfer acceptance. |
| `resources.catalog_root` | text | Required/optional | Optional read-only prepared catalog distribution directory; verified before serving. |
| `resources.static_assets_root` | text | Required/optional | Optional read-only complete UI package directory; no implicit checkout discovery. |
| `resources.api_base` | text | `/api/v1/` | Same-origin API path, or explicit HTTPS URL; browser enforces its page origin. No credentials/query/fragment. |
| `resources.login_redirect_path` | text | `/login/callback` | Same-origin absolute callback path without query, fragment, traversal or whitespace. |
| `resources.allow_loopback_http` | boolean | `false` | Permits HTTP only for explicitly selected loopback development endpoints. |
| `auth.providers_file` | text | Required/optional | Optional readable provider/binding TOML file; absent leaves authentication unavailable. |

## Native credentials, resources and lifecycle

The three database source-variable names must differ. Their PostgreSQL URLs require
explicit host, user and database; the control database must be separate from native
databases. Reader and writer principals must differ when using the same database.
`serve` loads reader/control credentials. `worker` and `config check` additionally
validate the mutation source. Startup independently inspects actual database identity
and reader privileges. A well-formed URL does not establish least privilege.
Provider secrets must use different source variables. Unknown `OPENMIS_*` variables
fail, except the reserved fixture configuration/manifest variables. Compose substitution
variables belong to Compose and should not be exported into the application process.

Required directories must already exist. Validation resolves symlinks, checks unsafe
overlaps among native storage, owned directories, manifests/configuration and resources,
and checks effective-user ownership and world-writable permissions. Permission probes
write only to validated OpenMIS-owned directories. Native committed roots are inspected
without writing. Runtime filesystem adapters additionally use anchored descriptors,
containment checks and inode/mount verification. Startup path validation alone cannot
protect subsequent file access.

Keep native database/storage identities, stored absolute references and share mappings
unchanged. Catalog/UI package directories are read-only resources, not writable state.
The state and staging directories can contain recovery evidence; do not clear them
as caches. Stop new admission and settle or recover accepted work before changing
credentials, roots, mounts, worker inventories or ownership. Physically retire the old
generation and repeat compatibility/ownership checks before starting its successor.
Changing a setting cannot invalidate already prepared transactions or revoke an open
file descriptor. See [handover](handover.md) and [fencing](writer-fencing.md).

## Authentication file

The selected provider file has no independent environment override hierarchy. It is
parsed strictly, up to 1 MiB, at startup. The following are its complete public fields.
Identifiers and endpoints are configuration data; passwords/tokens/client secrets are
sensitive. Bindings contain identity information and should be access restricted.

| Field | Default / requirement |
| --- | --- |
| `origin` | Required exact HTTPS origin, without a path. |
| `session_ttl_seconds` | 28800; 60–86400. Native identity expiry can shorten it. |
| `max_sessions` | 100000; 1–1000000. |
| `max_sessions_per_identity` | 32; 1–1024, no greater than global capacity. |
| `max_pending_challenges` | 1024; 1–65536. |
| `project_authorization` | Required boolean matching the native installation. |
| `project_authorization_users` | Required; currently only verified `.*` policy accepted. |
| `providers` | Required array of 1–32 provider definitions. |
| `bindings` | Empty by default; up to 100000 explicit mappings. |
| `providers[].id` | Required unique 1–128 byte alphanumeric/underscore/hyphen identifier. |
| `providers[].label` | Required nonempty display text. |
| `providers[].kind` | Required `oidc` or `ldap`; other modes fail. |
| `providers[].endpoint` | Required provider URL without embedded credentials. |
| `providers[].client_id` | Required nonempty for OIDC; forbidden for LDAP. |
| `providers[].client_secret_env` | Optional OIDC secret-source name; forbidden for LDAP. |
| `providers[].redirect_uri` | Required OIDC redirect on configured origin; forbidden for LDAP. |
| `providers[].start_tls` | LDAP only; false if absent. OIDC rejects this field. |
| `providers[].timeout_seconds` | 10; 1–60. |
| `providers[].allow_loopback_plaintext` | false; explicit numeric-loopback fixture opt-in only. |
| `bindings[].provider_id` | Required existing provider identifier. |
| `bindings[].subject` | Required nonempty exact provider subject, at most 4096 bytes. |
| `bindings[].native_user_name` | Required existing native username, at most 512 bytes. |

OIDC requires HTTPS except the explicit loopback option. LDAP requires LDAPS or
StartTLS except that same fixture exception. TLS verification remains enabled.
Provider/binding pairs are unique; sign-in does not provision users or grants.
Workers validate provider metadata without loading provider secrets. Changing providers
requires restart; replacing an identity authority requires a new provider ID. Binding
removal invalidates affected sessions when the new configuration is active.
See [authentication behavior](server-configuration.md#authentication-provider-configuration)
and [the example](../dev/auth.providers.example.toml).

## Browser, desktop, SDK and tool owners

The browser receives only the runtime `resources` bootstrap above. The same built UI
can target another deployment without recompilation; browser calls stay on its page
origin. The desktop injects a selected profile containing workspace name, API URL,
optional browser-sign-in callback and explicit loopback-HTTP permission. Its platform
preference/cache locations and directory override options are documented in
[desktop configuration](desktop.md#directories-and-running-outside-the-checkout). Bearer credentials
remain in Secret Service, separate from preferences and the web view.

Python and Rust SDK constructors take explicit endpoint/options objects. They do not
discover a global deployment. Per-client timeout, retry, concurrency, response-size,
TLS and credential options are described with exact defaults in
[Python SDK](api/python.md) and [Rust SDK](api/rust.md). Two clients retain independent
options; a retry of an uncertain mutation preserves its original key and intent.

Checkout tools have their own explicit input/output/scratch arguments and private
fixture bindings. They are not server settings. Use their `--help` and the owning
runbooks: [native fixture](native-cycle-fixture.md), [governance](governance-development.md),
[load runner](load-testing.md), [graphical runner](graphical-tests.md),
[desktop builder](desktop-builds.md), [SDK packages](sdk-packages.md). Tool roots may
derive from their executable/script checkout location; installed clients do not
require that checkout. Sensitive fixture JSON files remain private and are excluded
from version control. Supplying fixture-only settings never qualifies production.

## Constants and portability evidence

Protocol routes, file markers, the 8 MiB transfer chunk size, verified native relative
layout rules and immutable reference digests can be constants. Deployment endpoints,
credentials and absolute installation roots cannot. Reviewed exceptions and their
owners are retained in [constant-reviews.json](constant-reviews.json); architecture
checks run through `make check`. The BAM exporter's upstream `tmp`-component exclusion
is isolated to its explicitly chosen preparation workspace and produces a corrective
error; it does not restrict unrelated application paths.

The normative [Q01–Q08 matrix](../specs/001-openmis-foundation/contracts/configuration.md#4-required-evidence)
covers precedence, invalid configuration, two deployments, installed resources,
instance isolation, native path preservation, architecture and constants/tooling.
Historical foundation/client receipts provide scoped evidence. The final T149 run
must still use identical built artifacts on two isolated deployments with distinct
roots/endpoints, spaces/non-ASCII paths, unrelated working directories and read-only
application files. No static settings inventory or path scan substitutes for that run.
