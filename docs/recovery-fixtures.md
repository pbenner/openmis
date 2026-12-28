# Recovery acceptance fixtures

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
