# Isolated reference services

`xtask fixture prepare` now assembles and starts the pinned native AS/DSS/AFS and
PostgreSQL reference. `xtask fixture inspect` records its actual schemas, version
records, native authentication behavior and storage journals. `fixture seed --target
openbis-7.0.0 --profile acceptance` seeds native values and records lifecycle/file
observations through the native APIs. Seed a fresh prepared fixture once; repeated
attempts preserve existing evidence and fail. Each inspection retains an independent
evidence snapshot, including the pre-seed baseline. The current local
configuration is `dev/local/fixture.json`; the generated baseline is
`fixtures/manifests/openbis-7.0.0.json`.

```bash
export OPENMIS_FIXTURE_CONFIG="$PWD/dev/local/fixture.json"
cargo run --locked -p xtask -- fixture inspect --all
```

For a fresh fixture, adapt `reference.fixture.example.json`, use a new output directory
and container-name prefix, then run `fixture prepare --target openbis-7.0.0 --config`
with the configuration's absolute filename. Every relative host path is resolved from
that file's directory. Adjust relative paths when moving the example into `local/`.
T009's verified archive, pack inventory and extracted payloads are required inputs.
Python 3.11+ runs the native tooling; `--python` selects an interpreter. The driver is
embedded in the Rust binary, so inspection also works from an unrelated working
directory and a read-only binary directory.

The runner uses Podman and pinned Java/PostgreSQL images. The standard namespace mode
uses Podman's keep-id mapping and requires subordinate UID/GID ranges. This host uses
the explicitly selected `single-id-namespace` mode with local VFS storage and a nested
unprivileged user namespace. Native readiness and schema observations passed in that
mode; production filesystem ownership and fencing remain unverified.

The database has a private network namespace with no published ports; native services
join it. Preparation preserves existing output directories and named containers. Generated
credentials stay in the private fixture root; exported catalogs/logs redact passwords
and sessions. AFS adopts the UUID of the registered DSS for their shared store. The
native fixture uses file authentication; its first-login administrator bootstrap is
upstream behavior and must not become OpenMIS behavior.

`compose.yml` remains the broader deployment template for separate control and identity
services and later recovery tests. Those settings are not completed by the native
reference runner. Do not start a second Compose deployment against the runner's storage.

Required image/credential substitutions intentionally fail when unset. There are no
moving default tags. Create local service files under ignored `dev/local/`; keep all
credentials there and use different database principals for native readers, coordinator
generations, recovery, control-store migrations, and the fixture installer.

The legacy and control databases use different containers/volumes and loopback ports.
The service network is internal. AS/DSS/AFS automatic restarts are disabled. The two
native file services share committed content; OpenMIS staging is separate. Production
installations and externally named volumes are not supported by this fixture template.

After the fixture manifest is verified, use:

```bash
docker compose --env-file dev/local/reference.env -f dev/compose.yml --profile openbis-7.0.0 config
```

Handover and fencing remain later tasks. Neither native startup, seeding nor running
Compose establishes OpenMIS compatibility or handover safety. The seed covers the
configured baseline: optional archive, imaging, proteomics and ELN plugin profiles
are not enabled or certified.

## Separate control fixture

The verified control fixture is recorded in `fixtures/manifests/control-fixture.json`.
It uses a separate PostgreSQL container/data directory with distinct migration-owner and
runtime roles, in the native fixture's private network. It publishes no host port.
`tools/control_fixture.py` prepares a fresh instance through explicit output, manifest,
container-name, mount and port arguments; it refuses existing outputs. For example,
choose new paths/names and run from the documented checkout:

```bash
python3 tools/control_fixture.py --reference-config "$OPENMIS_FIXTURE_CONFIG" prepare \
  --output "$PWD/artifacts/fixtures/new-control" \
  --manifest "$PWD/artifacts/fixtures/new-control-manifest.json" \
  --name openmis-new-control --mount /new-control --port 55434
```

Run the registered Rust control-store tests inside the isolated network:

```bash
source dev/environment.sh
python3 tools/control_fixture.py --reference-config "$OPENMIS_FIXTURE_CONFIG" test \
  --manifest "$PWD/fixtures/manifests/control-fixture.json"
```

The helper builds the test binary, runs it in the pinned Ubuntu runtime, compares native
schema inventories and checks that rejected databases contain no control objects. Its
credentials stay in the fixture's private directory. The standard `make test-integration`
also runs this Rust suite when the explicit `OPENMIS_*_TEST_URL`, `_DATABASE` and `_ROLE`
variables identify reachable isolated databases. Missing prerequisites fail.

`openmis-coordination::control::initialize` is an explicit operator action. It verifies
the actual database name/principal, database ownership, nonprivileged distinct runtime
role and absence of non-control objects before invoking embedded SQLx migrations.
The migration ledger has lived in `openmis_control` from its first revision. Runtime
connections validate identity and migration checksums and cannot invoke migration DDL.
Installation registration is idempotent and starts with openBIS active, epoch zero and
OpenMIS read-only. Write-enabling handover and fencing remain subsequent tasks.

## Read-only server fixture

The server's typed settings, precedence, roots and current startup scope are documented
in [server configuration](../docs/server-configuration.md). `openmis.fixture.toml` paths
are relative to `dev/`; adjust them when copying that example into `local/`. Required
owned directories must exist. `reference.env.example` separates Compose substitutions
from runtime secret sources; only export the runtime variables to the server.

Exercise the built executable inside the native fixture's private network with a fresh
output directory:

```bash
source dev/environment.sh
python3 tools/server_fixture.py --reference-config "$PWD/dev/local/fixture.json" \
  --control-manifest "$PWD/fixtures/manifests/control-fixture.json" \
  --output "$PWD/artifacts/fixtures/new-server-check"
```

This creates a temporary SELECT-only native database login, starts two independently
configured instances with read-only application/native mounts, checks public health,
authentication failure behavior, writer-credential rejection, read-only worker startup
and secret-free logs. It compares selected research-row fingerprints and the complete
public relation inventory, stops its processes and removes the temporary login/grants.
Existing output/evidence is preserved. These checks do not certify native mutations,
production ownership/fencing, browser/desktop workflows or full Q03 relocation.


## Identity provider checks

The native directory reader checks direct and group-derived grants without writing the
legacy catalog. Run it in the native fixture network using `tools/control_fixture.py`
with `test --suite native-access` and the same explicit manifests above.

`tests/contracts/provider_protocols.rs` includes a local signed OIDC discovery/token
fixture and real LDAP interoperability tests. A locally extracted OpenLDAP package tree
is recorded in `fixtures/manifests/ldap-fixture-runtime.json`; no system package scripts
or services were installed. With that package tree available, select a fresh output
root and unused unprivileged loopback port:

```bash
python3 tools/ldap_fixture.py --sysroot "$PWD/.cache/ldap-sysroot" \
  --output "$PWD/artifacts/fixtures/new-ldap-check" --port 13890
```

The helper prepares synthetic directory entries, runs all four provider protocol tests
and stops the service. Credentials remain private. LDAPS/StartTLS rejection against
the plaintext fixture verifies there is no silent fallback; successful enterprise TLS
certificate provisioning remains installation-specific. The integration runner requires
explicit `OPENMIS_LDAP_TEST_URL`, `OPENMIS_LDAP_TEST_DN`, and
`OPENMIS_LDAP_TEST_PASSWORD` when running the provider target directly.

The operation-store tests require a **separate control fixture** from the read-only server
and session fixture. Prepare it with `tools/control_fixture.py ... prepare`, selecting a
fresh absolute output root and manifest, a distinct container prefix/mount and unused
private PostgreSQL port. Run `test --suite operations --manifest <absolute manifest>`.
The suite registers `operation-store-fixture` and explicitly enables only that isolated
control installation through its migration-role connection. It performs no native
mutations and does not establish writer fencing. Tests run sequentially because one
case measures the shared pending-operation capacity; within that case, two replicas
race for the same final admission slot. Keep `test --suite control` on the original
read-only control fixture, whose installation identity and mode remain unchanged.
