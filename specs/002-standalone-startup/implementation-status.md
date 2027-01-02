# Standalone startup implementation evidence

Local validation on 2027-01-02 used the installed Rust server, PostgreSQL
18.7 and a loopback OIDC issuer. All three [feature acceptance criteria](spec.md#success-criteria)
passed locally. These results cover a new OpenMIS installation and the
existing native startup boundary. They make no release, performance or
usability claim for [the foundation feature](../001-openmis-foundation/implementation-status.md).

## Reproducible checks

| Check | Result and scope |
| --- | --- |
| `make check` | Passed. Formatting, architecture for nine packages, schema and contract inventory, workspace lint, Python typing, Rust and Python tests, and desktop tests ran. The schema inventory covers 96 operations and does not certify their behavior. |
| `cargo test --locked -p openmis-server --test configuration` | 18 passed, including mode selection, precedence, inspection, relocation, conflicting inputs and redaction. |
| `make test-standalone` | 17 passed on disposable clusters with file-relative roots. Each launch uses a read-only copy of the binary, an unrelated working directory and explicitly supplied credentials. |
| `OPENMIS_TEST_ABSOLUTE_ROOTS=1 make test-standalone` | 17 passed with absolute roots. Both layouts include spaces and non-ASCII names. |
| Native startup and outage | Passed on an isolated copy of the real openBIS 7.0.0 fixture database. See the separate procedure and environment limitations below. |
| Hosted CI | The [standalone job](../../.github/workflows/checks.yml) installs PostgreSQL 18 and runs the same target. Hosted execution was unavailable in this local checkout. |

The [development guide](../../docs/development.md#standalone-startup-checks)
lists prerequisites and reproduction commands. The suite creates one private
cluster per scenario. The PostgreSQL administrator and recovery login remain
in the harness. Negative tests assert nonzero process exits and check
independent database or filesystem evidence.

## Acceptance evidence

### SC-001 — Creation, reuse and relocation

[Selection](../../tests/standalone/selection.rs),
[first launch](../../tests/standalone/first_launch.rs) and
[restart](../../tests/standalone/restart.rs) cover FR-001 through FR-003.
The [example](../../dev/openmis.standalone.toml) starts without a native
release or provider. Inspection and a pre-launch worker create no stores.
The server creates two databases, seals two name reservations under one
installation ID and closes privileged sessions before health succeeds.
The research store is initially empty and protected requests require login.
Runtime-only restart preserves database identities and migration counts.
A replacement state directory attaches with the saved ID.

### SC-002 — Recovery and isolation

[Recovery](../../tests/standalone/recovery.rs),
[isolation](../../tests/standalone/isolation.rs) and
[replacement after loss](../../tests/standalone/restart.rs) cover FR-004
and FR-005. Concurrent servers agree on one ID. The
[barrier harness](../../tests/standalone/support/barriers.rs) interrupts
13 committed setup boundaries. Proven progress resumes with the required
roles. A creation intent or unmarked target stops for inspection. Recovery
after both markers succeeds without CREATEDB. Loss of one or both stores
does not authorize replacement from an empty host.

The suite also exercises a competing database creator, loss of the lock
session, overlapping and reversed targets, a missing reservation row,
unexpected grants, different clusters, unavailable and unauthenticated
connections, TLS refusal, timeouts, changed owners, disabled authorization
triggers, missing relations and invalid migration history. Refusals leave
the affected catalogs intact and avoid publishing a new binding.

### SC-003 — Enrollment and saves

[Authentication](../../tests/standalone/auth.rs),
[workspace](../../tests/standalone/workspace.rs) and
[writer failures](../../tests/standalone/writer_failures.rs) cover FR-006
and FR-007. The suite exercises enrollment during setup and once offline,
concurrent attempts, rollback, invalid signatures, unrelated subjects,
live-service exclusion and revocation. Each enrollment path creates one
attributed space, polls the operation to completion, restarts both
processes and replays the original request. The operation, actor and
space identity remain stable. Conflicting key reuse is rejected.

Zero or insufficient prepare capacity, an incorrect writer, different
inventories, coordinator startup failure, a pending fence, a stale epoch and
registration loss close admission. The [fencing harness](../../tests/standalone/support/fencing.rs)
terminates a real worker after claim, during the write, after prepare and
after a durable commit. An unlinked request receives no 202. Stale claims
cannot be taken over on restart. The operator fences the database login,
verifies process retirement, advances the recovery epoch, reclaims the
job and resolves the original decision. Undecided operations abort with
zero spaces. The committed operation publishes exactly one attributed
space. No prepared transaction or active claim remains. The recovery
profile is limited to the [same Linux host and namespaces](../../docs/writer-fencing.md#standalone-spaces)
with no file participants. Recovery leaves admission blocked.

## Native regression and limits

The existing rootless Podman environment reported a stale pause process and
missing subordinate UID ranges. Its container-network startup harness could
not run. The original fixture was left unchanged. For the native regression
a private copy of its PostgreSQL 18 data directory was launched on a private
Unix socket with TCP disabled. A new restricted SELECT login and an isolated
control database were provisioned in the copy using the existing
[control initialization test](../../crates/coordination/tests/control.rs).
The site used the [legacy configuration shape](../../tools/server_fixture.py)
without a mode, the original release manifest and separate local roots.
The API returned HTTP 200 on health and the worker remained attached.
Pointing only the native reader at an unavailable endpoint caused both
roles to exit unsuccessfully. Database names, OIDs, native relation inventory
and person count were unchanged. The clone reported a libc collation-version
difference between the fixture and host. This check covers startup and
outage behavior only. Java services and container networking were not tested.

## Constitution review

| Principle | Finding |
| --- | --- |
| I. Cohesive code | Deployment selection and service assembly stay in the server. Coordination owns reservation, fencing and publication. The standalone adapter owns the research schema. |
| II. Automated tests | Acceptance and failure tests exercise real processes, independent SQL observations and verified login. A saved result is compared as a typed value so JSON key ordering cannot strand a committed operation. |
| III. Explicit interfaces | [Startup](contracts/startup.md) and [operating instructions](../../docs/operations.md#standalone-enrollment-and-saves) describe the settings, command, credential phases and refusal behavior. Existing API DTOs and routes are reused. |
| IV. Controlled complexity | One maintenance reservation protects against loss of both stores. Spaces use one PostgreSQL participant and no storage broker. No new package, database engine or authentication protocol was introduced. |
| V. Reproducibility | Locked builds, private disposable clusters, the controlled provider and CI target are documented. Hosted CI and the native container topology remain unverified here. |
| VI. Portable configuration | The suite covers both path layouts, read-only installation, independent working directories, explicit source precedence, redaction and pinned replacement. |

No constitutional exception was requested. Reference-hardware testing and
observed researcher sessions remain separate foundation gates.
