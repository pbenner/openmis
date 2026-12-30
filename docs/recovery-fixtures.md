# Recovery acceptance fixtures

## Public native mutation scenarios

The US5 runner uses a separate, patched openBIS 7.0.0 copy and its own control
cluster. Every record edit and file publication is admitted through the actual
HTTP service. The real dispatcher is interrupted at a measured coordinator or
storage checkpoint. Recovery receives the original retained decision only after
the physical fencing command excludes the generation's processes, SQL roles,
sessions and storage access. Java readback follows retirement of the Rust writer.

```bash
target/debug/xtask scenario recovery --fault-points after-decision \
  --public-settings "$OPENMIS_COLLABORATION_SETTINGS" --fixture-only

target/debug/xtask scenario recovery --fault-points all \
  --public-settings "$OPENMIS_COLLABORATION_SETTINGS" \
  --case-report "$PWD/artifacts/my-fresh-native-recovery-matrix.json" --fixture-only

target/debug/xtask scenario stale-coordinator-and-writer-fencing \
  --case stale-live-owner --public-settings "$OPENMIS_COLLABORATION_SETTINGS" \
  --fixture-only
```

`OPENMIS_COLLABORATION_SETTINGS` must point to a private absolute JSON file with
format `openmis.collaboration-scenarios/1` and `fixture_only: true`. It binds the
isolated native copy, independent control cluster, executable, source/reference
identity, committed storage root, catalogs, UI bundle and evidence directory.
It is the same explicit service setup used by the US5 collaboration scenarios.
Never select the pristine reference or a production installation. The settings
are checked before native work starts; unsupported cases fail without claiming
acceptance. The executable must remain unchanged during a writer generation.

The public matrix selects nine record crash checkpoints, eleven file checkpoints,
live-owner exclusion, failed fencing, an inaccessible storage participant,
partial-publication readers, and response loss/replica replay/receipt pruning.
Comma-separated case names select a subset. Each case has a fresh evidence root
and a separate writer generation. A failed case stops the matrix and retains its
completed case references and failure state. Unresolved work is preserved for
explicit recovery; the runner never changes COMMIT to ABORT to clean up a failure.

For live-owner testing, the worker remains alive at a durable COMMIT checkpoint.
SIGSTOP prevents heartbeat renewal; the fixture operator advances only that
job's lease deadline. The production reclaim and recovery-claim APIs must still
refuse ownership transfer. The controller then excludes the entire physical
generation. This is a controlled lease-expiry test, not a wall-clock timing test.
The pruning case similarly ages one completed control receipt before calling the
production seven-day pruning API. Native records and history are never aged.

Reports retain full native before/after observations and derive preservation
comparisons from the baseline row and file identities. New scenario records and
files are recorded separately. Existing research data, history, schemata and
service configuration must remain unchanged. Passing a single scenario does
not establish the entire matrix or production compatibility; the actual current
execution status is recorded in the feature implementation status.

## Collaboration and graphical acceptance

The same explicit isolated settings also drive `cargo test -p xtask --test
collaboration` and `--test collaboration-ui` (set `OPENMIS_GRAPHICAL_CLIENT=browser`).
Run these native targets sequentially with `--test-threads=1`; each case owns the
fixture's writer generation. The browser uses the packaged shared WASM UI and
forwards actual service replies. It can delay or discard a real response, but
does not manufacture application results.

Collaboration checks create new records and compare independently fetched Java
history after handback. Controlled timestamp-preserving drift is restricted to
new specimens in the current fixture generation. A second principal receives
one reversible fixture-space grant, which is removed by exact row identity.
Permission and session revocation checks include late replies to formerly
authorized reads. History display includes native integer arrays containing NULL
and values beyond JavaScript's exact integer range, using the original seeded
native type without changing its definitions.

Delete/restore validation uses separate exclusive writer generations for Java
readback. Observing a later Java edit through the public Rust service requires a
further handover to Rust and a final return to Java. The publication gate remains
closed to Rust reads while Java owns the installation.

In the pinned 7.0.0 API, `getSamples` omits trashed records. The lifecycle runner
verifies that omission and actual `searchDeletions` membership, then compares the
trashed record's complete fixture properties, relationships and attributed
intervals with independent native SQL observations. Those comparisons are
explicitly labelled `native-sql`. Active/restored records and their history use
Java's normal API. No native deletion/restore is added merely to make a read work.

`tools/collaboration_acceptance.py` collects the 34 required native/recovery/browser
cases only after their measured reports and successful validation logs are
selected in a hash-bound T116 inventory. It rejects missing cases, altered evidence,
unresolved participants, failed preservation and fabricated browser responses.
Its output is story acceptance, not T150 compatibility certification.

## Earlier coordinator protocol fixture

The foundation runner executes the real Rust coordinator in a disposable, managed
container with two PostgreSQL participants and a POSIX storage participant. It records
and synchronizes a checkpoint, then waits while the controller inspects durable state.
The controller sends SIGKILL without Rust unwinding. Recovery starts only after the actual
installation fencing CLI verifies process retirement, database sessions, login roles,
role paths, prepared transactions and the complete configured resource inventory.

The fixture combines coordinator and storage capabilities in one trusted test process.
This exercises the protocol; it does not certify the later production worker/broker
assembly, application-family handover, hardware power-loss durability or native record
mutation semantics. The native openBIS fixture is read only during these scenarios.
Its three database schema dumps are fingerprinted before and after each case, excluding
only pg_dump's random psql restriction keys. Scratch databases, roles and files are separate.

From the workspace, with the verified reference and a separate control/participant fixture:

```bash
source dev/environment.sh
export OPENMIS_FIXTURE_CONFIG="$PWD/dev/local/fixture.json"
export OPENMIS_RECOVERY_CONTROL_MANIFEST="$PWD/fixtures/manifests/fencing-fixture.json"
cargo test --locked -p xtask --test recovery -- --test-threads=1 --nocapture
```

The control manifest must describe the private PostgreSQL 18 fixture, its Unix socket,
private namespace, migration/runtime credentials and `participant_a`/`participant_b`
databases prepared by `tools/participant_fixture.py`. It must have sufficient prepared
transaction capacity. Provisioning instructions are in [writer-fencing.md](writer-fencing.md).
Each case creates a new control database and generation roles. The test runner executes
`xtask` from an unrelated temporary directory; embedded tooling and explicitly mounted
executable/configuration files provide everything it needs. `TMPDIR` may select another
existing absolute evidence root, including paths with spaces and Unicode.

The control/copy fixture launcher uses PostgreSQL `dynamic_shared_memory_type=mmap`.
Retained per-test databases can otherwise exhaust the small `/dev/shm` mount in a
rootless container. Its startup command initializes only when `PG_VERSION` is absent,
so restarting a fixture preserves existing databases and prepared transactions.
This setting belongs to isolated test clusters, not the native Java reference or a
production deployment recommendation. Preserve incident databases and prepared work
when adjusting fixture capacity.

For one case, use a unique run ID and a new absolute report path:

```bash
export OPENMIS_RECOVERY_RUN_ID="recovery-my-unique-run"
cargo run --locked -p xtask -- scenario recovery \
  --fault-points after-first-resolution --config "$OPENMIS_FIXTURE_CONFIG" \
  --case-report "$PWD/artifacts/my-new-case.json" --fixture-only
```

Its report parent must exist, and its `fixture` subdirectory must be unused. The registered
Rust suite selects fresh roots automatically and is the entry point for all cases. Reports
are bounded by the test harness and contain actual observations, ordered worker/controller
events and immutable decision rows. A process exit code or success label alone cannot pass.
Private configuration stays in mode-0600 files under a mode-0700 directory; session bearer
values are never written to reports. Unsupported cases and missing dependencies fail.

The matrix covers intent, one/all prepares, durable COMMIT, each database/file resolution,
completion, response loss and both file-renaming boundaries; cancellation on either side of the decision; same-key replay
from separate processes, changed intent, native preconditions and aged response pruning;
all publication reader kinds and a pinned download; prepared-capacity rejection; expired
job leases with live stale writers; failed database/storage fences and inaccessible
participants; and deliberately contradictory native evidence after a completed fence.

The replay visibility scenario uses the actual HTTP receipt handlers, persisted seeded
sessions and fresh native identity/grant lookup, with a controlled target-visibility
adapter. Real provider authentication has its own LDAP/OIDC suite. The partial-publication
scenario exercises the shared reader permits; native research reader adapters are later
story work. These distinctions are recorded in the evidence.

Incomplete fencing preserves the epoch and COMMIT, marks pending operations as recovering,
and blocks fresh admission. A native contradiction discovered *after* verified fencing may
have a new recovery epoch, but cannot reverse COMMIT or release publication barriers. The
original T019 test combined these different situations; the executable matrix separates
them and compares the declared participants with the actual checkpoint inventory.

Failed-fence and contradiction cases deliberately retain prepared work, journals and control
records. Do not clear them with automatic rollback or reinterpret them as successful cleanup.
Use a fresh scratch cluster for later regressions when these incidents consume its test
budget. Completed containers are removed; the original immutable writer ID cannot restart.

## Interrupted handover with unfinished staging

The local handover operator accepts `action: "recover_retired"` for a Rust-source
handover whose native operations have settled but whose staging still prevents
activation. Use the same explicit inventory and handover identity. The controller
freshly checks retired worker absence, exclusive roots, and database fences, then
advances to a blocked recovery epoch. It retains any matching unfinished fencing
attempt and rejects a different inventory. Normal admission stays closed.
Trusted transfer maintenance can then expire eligible uploads and reclaim only
unclaimed, terminal staging using that recovery ownership. Do not edit ownership
rows or remove staging to bypass the controller.

The T123 interrupted graphical fixture exercised this path after staging 985
chunks, including a rejected mismatched inventory and complete fenced cleanup.
Its subsequent Java launch is disposable fixture setup; the old control database
remains blocked. This does not certify production family activation or the full
compatibility matrix.
