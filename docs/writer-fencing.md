# Writer generation fencing

`xtask fence --config /absolute/path/operator.json` is a local installation operation.
It retires one **OpenMIS** generation and grants a new recovery epoch. It leaves ordinary
mutation admission blocked. Initial openBIS handover, automatic mutation recovery,
coordinated reader publication and re-enabling admission belong to separate tasks.
There is no public HTTP endpoint that accepts these credentials or host commands.

The operator supplies the complete configured database and worker inventory. The controller
checks it against the registered native database names when present, every unresolved
participant and the immutable inventory of an earlier fencing attempt. A control-store
session lock serializes controllers. Admission is durably blocked before physical actions.
An incomplete proof set cannot advance the epoch. After all proofs succeed, one control
transaction records the evidence, advances the epoch and assigns pending operations to
recovery; existing decisions and participant identities remain unchanged.

## Supported installation profile

- PostgreSQL 18 generation logins have no superuser, database/schema ownership,
  role-management, replication or row-security bypass privileges. A normal participant
  driver rejects membership in other login roles. API replicas have no generation secrets.
- The selected controller is an explicit DBA installation tool. Its PostgreSQL superuser
  credentials reside in private local files and are never given to workers. It disables
  retired logins, removes their incoming/outgoing role memberships except the controlled
  recovery path, terminates their sessions and verifies that none remain. An unlisted login
  with access to a retired role blocks fencing. Prepared transactions are inventoried and
  preserved; this driver never resolves them.
- The separate recovery login uses NOINHERIT, has no administrative privileges and may
  explicitly assume the original transaction owner through SET ROLE. Retired workers must
  have no path to this identity. The permission arrangement is tested on PostgreSQL 18.7.
  Automatic decision-driven recovery remains the coordinator's responsibility.
- Workers run under the **local Podman 4.9 profile**, with private PID/IPC/network
  namespaces, a read-only container root, no capabilities, no-new-privileges and no restart
  policy. IDs are full immutable container IDs, with `openmis.installation`,
  `openmis.epoch` and `openmis.role` (`mutation` or `storage`) labels. Live process
  namespace and capability checks supplement runtime inspection. Remote runtimes,
  host namespaces, device mappings and missing isolation evidence are rejected.
- Mutation workers receive no writable native-storage mounts. Storage brokers receive
  only their exact configured roots. Additional mounts are allowlisted read-only regular
  files; broad host directories, runtime sockets and shared mount propagation are rejected.
  The operator/runtime service remains outside worker namespaces and mounts.
- Retirement kills the private namespace's init, waits for stopped state, verifies it,
  removes the immutable container ID and checks its absence. This removes that worker's
  execution/network context and writable mounts and prevents restart of the same ID.
  Namespace termination also closes descendant-held file descriptors. A test releases a
  waiting long write after retirement and verifies unchanged bytes.

The runtime inventory includes all containers labeled for the installation and epoch,
including stopped containers. An omitted ID blocks the attempt. After individual
retirement, the controller rechecks that this runtime generation is empty before the
control transaction can advance ownership.

The rootless single-UID fixture runs the Rust probe as container UID 0 with all capabilities
dropped. Unlike the native Java/PostgreSQL fixture, it needs no nested user-mapping helper.
It passes the process, descriptor and restart probes. This evidence covers the stated
managed-container profile, not arbitrary host processes, remote supervisors or every
production filesystem. Supervisors must not create replacement containers for retired
epochs; only the serialized installation controller may create a new generation.

If a participant is unreachable, a runtime identity is missing, isolation cannot be
verified, or fencing is interrupted, writes stay blocked and prepared work is retained.
Do not treat elapsed time or absence of a process name as proof. Runtime metadata loss or
an interrupted removal without retained proof requires operator investigation; the tool
does not manufacture a retirement proof from a missing container. Each retry retains the
same inventory and uses a new report file. Never manually roll back a transaction whose
durable decision is COMMIT.

## Configuration

See [fencing.operator.example.json](../dev/fencing.operator.example.json). The selected
JSON and every URL file must be regular files with mode 0600 or stricter. Unknown fields,
oversized inputs and missing paths fail explicitly without echoing secret contents.
Every relative file/root is resolved against the selected configuration file's directory.
The engine executable is an explicit absolute path or a path relative to that directory;
its remaining arguments and environment are operator-owned inputs. All native roots and
container IDs must match the running installation. The report path must be new.

A registered storage resource also requires `storage.native`, `storage.staging` and
`storage.state` host paths. The controller checks their filesystem/inode identities
against registration and verifies that the worker's allowed writable mounts cover
all three. It checks all registered resources and rejects overlapping storage roots,
missing mappings, wrong directories and uncovered roots. These checks run before
retirement and again before ownership advances. A common mounted ancestor can contain
the distinct native/staging directories required by the
[storage participant](storage-participant.md); resource-name matching alone is insufficient.

The control connection uses the verified runtime role of the separate control database.
Each database connection uses the explicit installation DBA role. Worker identities and
recovery identities are names only in this configuration; their passwords are not needed
by the fencer. Secrets and the engine socket must never be mounted into workers.

## Checks

`cargo test -p openmis-coordination --test fencing` exercises generation credentials,
existing sessions, alternate role paths, preserved prepares and recovery role assumption.
The `storage_fencing` and `fencing_controller` suites also require the local container
engine. Build `cargo build -p openmis-coordination --example fencing_probe` and
`cargo build -p xtask`, then set explicit absolute `OPENMIS_FENCING_PROBE`,
`OPENMIS_FENCE_CLI`, `OPENMIS_FENCING_OUTPUT_DIR` and `OPENMIS_FIXTURE_CONFIG` paths.
The output root retains unique run directories; tests never reuse their data files.

Controller tests need the control and participant fixture variables. A separate
`tools/control_fixture.py prepare --host-socket` fixture exposes its Unix socket inside
the private configured root, without a host TCP port. `tools/participant_fixture.py`
derives its private connection URLs from that manifest. Load their mode-0600 environment
files only into the local test process. The combined tests retain their control databases,
decisions and reports; they verify failed proof sets, unavailable participants, serialized
controllers, complete takeover, prepared resolution and the operator CLI outside the
checkout. They do not mark research mutations complete or release publication barriers.

Protocol references: [PostgreSQL role revocation](https://www.postgresql.org/docs/18/sql-revoke.html),
[backend termination](https://www.postgresql.org/docs/18/functions-admin.html), and
[Podman process isolation](https://docs.podman.io/en/v4.9.3/markdown/podman-run.1.html).

## Standalone spaces

Standalone has one PostgreSQL participant named `research` and no file
participants. A separate local Linux profile records each worker's boot,
PID and user namespaces, UID, PID, generation, writer role and prepare
budget during admission. This profile requires a shared, visible procfs on
the same boot and in the same namespaces. Terminate and reap every worker
and disable restart supervision. A missing host identity, live process,
reused PID or remaining registration prevents retirement. Other deployment
topologies need an independently supported fencing profile.

The operator library starts with `ControlStore::begin_standalone_fence` and
the single recorded database target. It blocks admission and verifies the
registered inventory. Use the existing `fence_database` driver with a separate
DBA and restricted NOINHERIT recovery login authorized to assume the retired
writer. Pass its proof to `FenceGuard::finish_standalone`. The controller
checks physical process retirement and session exclusion before recording
evidence and advancing the epoch. This profile rejects any file bindings.
The native Podman profile continues to require the complete container proof.

Use the verified recovery epoch with `JobQueue::reclaim_fenced` and
`claim_recovery`. Resolve the linked operation with `Recovery::recover` and
`SpaceVerifier`, publish the resulting proof, then finish the claim.
Reconcile all effects against the original IDs and decisions. A verified
fence leaves the installation blocked. The executable never advances the
epoch on timeout, automatically rotates a generation or reopens a block.
The [disposable integration harness](../tests/standalone/support/fencing.rs)
demonstrates the library sequence with isolated credentials.
