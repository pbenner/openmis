# Server configuration and authentication

The complete, current setting inventory, precedence, path bases, resource ownership
and lifecycle rules are in [configuration.md](configuration.md). The ordinary server
executable remains read-only; implemented mutation services are assembled separately
by the fenced native acceptance harness. See [operations.md](operations.md) for the
current deployment scope. This page describes authentication behavior shared by those
assemblies.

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

