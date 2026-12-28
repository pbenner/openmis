# Server configuration and read-only startup

`openmis-server config check`, `serve`, and `worker` share the typed configuration
loader. Select a file with `--config PATH`; `--set section.key=value` overrides one
setting. Precedence is options, environment, selected TOML file, portable defaults.
Unknown keys and malformed provided values fail, including an invalid lower-priority
override. Each environment name is `OPENMIS_` plus the uppercased key with dots
replaced by underscores, for example `OPENMIS_HTTP_ACTIVE_REQUESTS`.

A relative `--config` argument is resolved once by the entry point. Every relative
path setting, including options/environment overrides, uses that file's directory.
With no file, supply an absolute `--base` for relative paths; absolute path settings
need no base. No application configuration is discovered from the checkout or CWD.

| Setting | Type | Default / required |
| --- | --- | --- |
| installation.profile_id | string | Required; current startup supports `openbis-7.0.0` |
| installation.manifest | file path | Required, readable JSON release manifest |
| installation.write_admission | boolean | false; true rejected until verified fencing exists |
| http.bind | IP socket address | Required; port zero allows an OS-selected listener |
| http.active_requests | positive integer ≤65536 | 128 |
| http.file_streams | positive integer ≤4096 and ≤active requests | 16; reserved for future file handlers |
| http.request_timeout_seconds | positive integer ≤3600 | 30 |
| http.max_request_bytes | positive integer ≤1 GiB | 16777216 |
| legacy.read_url_env | environment variable name | OPENMIS_LEGACY_READ_DATABASE_URL |
| legacy.max_connections | positive integer ≤1024 | 12 |
| control.url_env | environment variable name | OPENMIS_CONTROL_DATABASE_URL |
| control.database_name | string | Required; must match URL and initialized control identity |
| control.max_connections | positive integer ≤1024 | 8 |
| worker.mutation_url_env | environment variable name | OPENMIS_WORKER_DATABASE_URL |
| worker.max_connections | positive integer ≤1024 | 8; future mutation connections |
| worker.max_concurrent_jobs | positive integer ≤4096 | 8; future durable dispatch |
| storage.committed_root | native directory path | Required; never created or written during inspection |
| storage.state_root | owned directory path | Required |
| storage.staging_root | owned directory path | Required |
| storage.cache_root | owned directory path | Required |
| storage.temporary_root | owned directory path | Required |
| storage.log_root | owned directory path | Optional; absent means stderr |
| storage.chunk_bytes | positive integer | 8388608; current wire contract requires exactly this value |
| storage.max_payload_buffer_bytes | positive integer ≤2 GiB and ≥chunk size | 16777216; future streaming bound |
| resources.static_assets_root | directory path | Optional; serving assets belongs to T031 |
| auth.providers_file | file path | Optional; selected authentication provider/binding TOML |

All path values share the explicit base rule above. Required directories must already
exist. Resolve symlinks before checking overlaps: native storage, each owned directory,
configuration/manifest files and static assets cannot overlap unsafely. Owned directories
must belong to the effective process user and cannot be world writable. After validating
all settings/roots, permission probes create and remove a temporary file only in owned
directories. Logical-name validation rejects traversal and escaping links; later file
adapters must also use race-safe anchored opens, not just this path resolver.

The three database source variables are distinct and contain sensitive PostgreSQL URLs
with an explicit host, database and user. They are omitted from debug/effective JSON
and errors. `serve` loads only the reader/control values; `worker` and `config check`
also validate the mutation value. The foundation worker does not connect through it.
The reader and writer principals must differ. URLs are configuration inputs only:
startup separately checks actual database/user identity and privileges. Reserved
tooling variables `OPENMIS_FIXTURE_CONFIG` and `OPENMIS_FIXTURE_MANIFEST` are ignored;
other unknown `OPENMIS_*` variables fail. Compose substitutions belong to Compose,
not the server's exported environment.

Startup requires an explicitly initialized control store and registered installation
whose release identity matches the selected manifest. It performs no migrations or
automatic registration. The native pool uses read-only transactions and statement
deadlines; admission rejects superuser/owner/write access, including reachable roles,
schema creation, sequences and executable security-definer application functions.
This establishes a restricted connection, not full native behavior compatibility.
Pool acquisition is bounded to 10 seconds, startup connections to 15 seconds, and all
currently implemented HTTP bodies/deadlines/concurrency to their configured limits.

`GET /api/v1/health` is public process liveness. Capabilities require a verified
persisted session and reread installation state. Without configured authentication,
missing credentials yield 401 and supplied credentials yield 503. With authentication,
invalid or revoked credentials yield 401. Only health, capabilities, provider discovery
and configured session routes are advertised. Writes remain disabled, search unavailable,
and model revision empty until its adapter exists. The worker waits for shutdown with
dispatch disabled. SIGINT/SIGTERM stop both entry points.

Tracing emits JSON for explicit OpenMIS targets only. Request records contain generated
trace IDs, matched route templates, method, status and elapsed time. They never include
raw URLs, query strings, headers, bodies or SQL errors. An optional log directory receives
a newly created `openmis-PID.jsonl`; existing files are preserved. No environment-driven
logging filter is loaded. Changes to paths/ownership settings require stop/reconfigure/start.

## Authentication provider configuration

Select a file based on `dev/auth.providers.example.toml`. Its top-level fields are
`origin` (exact HTTPS origin), `session_ttl_seconds` (60–86400, default 28800),
`project_authorization` (required native setting), `project_authorization_users`
(required; the verified baseline is `.*`), `providers` and explicit subject `bindings`.
Other Java project-user matching policies are rejected until a verified adapter exists.
The binding key is `(provider_id, subject)` and maps to an existing native username
exactly; unknown, duplicate, expired or inactive identities do not gain access. Neither
external groups nor a first login create native users or grant administrator rights.

Each provider declares `id`, `label`, `kind`, `endpoint`, optional provider-specific
fields, `timeout_seconds` (1–60, default 10), and optional
`allow_loopback_plaintext` (default false). Every listed provider is required; unknown
kinds fail configuration. OIDC supports authorization-code/PKCE with an explicit
`client_id`, optional `client_secret_env`, and an exact `redirect_uri` on the configured
origin. LDAP supports credential binding with the configured DN as subject, LDAPS or
`ldap` plus `start_tls=true`. Plaintext is only allowed by explicit opt-in for numeric
loopback fixtures. Device-code and native file-auth providers are not advertised.

OIDC uses openidconnect 4.1.0; LDAP uses ldap3 0.12.1. HTTP follows no redirects and
ignores ambient proxy discovery; provider responses and deadlines are bounded. OIDC
checks issuer, audience, signature, nonce, expiry, state, PKCE and access-token hash
through established library APIs, refreshing discovery/JWK metadata on completion.
LDAP uses an explicitly selected Rustls AWS-LC provider with native certificate roots;
normal platform certificate configuration applies, including rustls-native-certs'
`SSL_CERT_FILE`/`SSL_CERT_DIR` overrides. TLS verification is never disabled.

Provider secrets must use different source variables from database credentials.
Effective/debug configuration omits them. Workers validate provider metadata but do
not load these secrets or perform provider discovery. API startup assembles provider
clients and a read-only native identity directory. The explicit control-store migration
step must apply all shipped migrations before server startup; the server never migrates
on login. Migration 0003 revokes early development sessions lacking a validated subject.

Session capacity is bounded by `max_sessions` (default 100000, maximum 1000000),
`max_sessions_per_identity` (default 32, maximum 1024 and no greater than the global
limit), and `max_pending_challenges` (default 1024, maximum 65536). Values must be positive.
Issuance serializes capacity checks in the control database; exhausted capacity returns
429. Expired/revoked sessions and expired/consumed challenges are cleaned during issuance.

The six authentication routes are `GET /api/v1/auth/providers`,
`POST /api/v1/auth/sessions`, `POST /api/v1/auth/sessions/complete`,
`GET /api/v1/auth/session`, `DELETE /api/v1/auth/session` and
`POST /api/v1/auth/session/refresh`. Provider discovery is public and lists only
configured modes. Credentials login takes the mapped native username and provider
password; OIDC browser redirect takes the exact configured redirect URI. Both support
cookie or bearer session mode. Device-code login is rejected and not advertised.

Cookie sessions require HTTPS at the browser-facing endpoint. Configure the reverse
proxy accordingly; request `Host` and forwarded headers never override the selected
origin. `__Host-openmis` is Secure/HttpOnly/SameSite=Lax, Path=/, without Domain. Cookie
login requires exact Origin and OIDC completion additionally requires the initiating
browser's `__Host-openmis-login` cookie. Send only `state` and `code` in the completion's
`provider_response`. Pending challenges expire after five minutes and are consumed once.
`X-CSRF-Token` is returned for cookie issuance and inspection; send it with the configured
Origin on mutations. All authentication responses disable caching. Bearer sessions return
a credential only on creation or refresh. Never put it in browser local storage.

Refresh rotates credentials atomically while retaining absolute expiry; a new login is
required to extend lifetime. Inspection never reveals an existing bearer token. Native
identity expiry bounds session lifetime, and identity validity, provider binding and
permissions are rechecked on protected requests. Removing a binding invalidates its
sessions. Use a new provider ID when replacing an identity authority. Logout revokes
shared state immediately and clears the browser cookie. Only SHA-256 session-token
digests are stored; transient OIDC secrets are erased upon challenge consumption.

`tools/auth_fixture.py` runs real OpenLDAP provider and HTTP session checks inside the
existing reference fixture's private network. Supply absolute `--reference-config`,
`--control-manifest`, `--sysroot` (verified extracted LDAP packages) and a fresh `--output`,
plus a unique `--name` and unprivileged `--port`. No ports are published; the temporary
LDAP container is stopped after the run. `tools/control_fixture.py ... test --suite
sessions` separately exercises durable expiry, revocation and concurrent rotation.

