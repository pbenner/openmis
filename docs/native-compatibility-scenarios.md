# Native compatibility scenarios

T054 implements nine registered story test groups against the patched 7.0.0
fixture. Their 30 case executions cover reads, nullable arrays, durable mutations,
two bidirectional cycles, authorization, eight unsupported-installation cases,
writer exclusion in both directions, eight interruption/reversal cases and seven
unresolved-work cases. Each run produces measured before/after evidence.
Only a complete passing run can qualify the `native.records` core scope. Full
product compatibility, metadata mutation, file writes and client acceptance remain
separate later gates.

The completed T054 run passed all 30 cases and then passed ordinary qualified
controller activation in both directions. The current
[US1 receipt](../artifacts/acceptance/us1.json) links the archived measurements,
scoped profile, exact tested worker and final validation logs.

## Explicit inputs

Use the isolated physical-copy fixture with the
[required local patch](openbis-7.0.0-null-array-history.md), a restricted native reader,
and an initialized separate control store with the native file roots registered.
The upstream seed manifest remains a provenance input. `compatibility_fixture.py`
creates the physical copy and restricted reader. Mutable native routines are
granted explicitly to inventoried writers instead of being executable by PUBLIC;
the reader has SELECT access and a read-only transaction default. Research rows,
schemas and committed bytes are preserved. Apply the documented local history
patch to the copied AS/DSS libraries before binding scenarios.

After preparing a separate control PostgreSQL fixture with `control_fixture.py`
(host socket enabled, network bound to the copied native database), create fresh
private scenario bindings:

```bash
uv run --frozen python tools/control_fixture.py \
  --reference-config "$OPENMIS_FIXTURE_CONFIG" prepare \
  --output "$CONTROL_ROOT" --manifest "$CONTROL_MANIFEST" \
  --name "$CONTROL_CONTAINER_PREFIX" --mount "$CONTROL_NATIVE_MOUNT" \
  --port "$CONTROL_PORT" --host-socket \
  --legacy-role fixture_reader \
  --legacy-password-file "$FIXTURE_ROOT/private/reader-password"

uv run --frozen python tools/compatibility_setup.py \
  --fixture-config "$OPENMIS_FIXTURE_CONFIG" \
  --control-manifest "$CONTROL_MANIFEST" --output "$BINDINGS_OUTPUT" \
  --worker "$XTASK_BINARY" --fencing-probe "$FENCING_PROBE_BINARY" \
  --profile "$CANDIDATE_PROFILE" --patch-manifest "$PATCH_MANIFEST" \
  --catalog-queries "$CATALOG_QUERIES" \
  --default-datastore DSS1 --share 1 --fixture-only
```

All path variables are explicit absolute paths. Use the repository's patched
candidate, patch manifest and `crates/compatibility/src/assessment/catalog_queries.json`.
The output directory must be new. This command initializes a separate read harness,
registers its file roots, verifies the compiled adapter against fresh catalogs and
writes `scenarios.json`. It also creates a native fixture object containing XML and
nullable/empty arrays, recording its identity and exact input values before any read
preservation window. It issues no new native writer credential or qualification.
Set `OPENMIS_COMPATIBILITY_SETTINGS` to that file. Deployment paths are derived
from the fixture configuration, never the developer's checkout location.

Set these variables to absolute paths supplied by the operator:

- `OPENMIS_FIXTURE_CONFIG`: the patched physical-copy fixture configuration.
- `OPENMIS_FIXTURE_MANIFEST`: the frozen upstream seed manifest.
- `OPENMIS_COMPATIBILITY_SETTINGS`: a private scenario settings file described below.
- `OPENMIS_CASE_REPORT`: a fresh report filename in an existing output directory.

The scenario settings object has `format: "openmis.compatibility-scenarios/1"`,
`fixture_config` (the same absolute configuration path), `read_worker_settings`
(an absolute private worker-settings path), and `databases`. The latter maps
`main`, `messages`, and `pathinfo` to an explicit `system_identifier` and a
`connection` containing `url_file`, `database`, and `role`. Endpoint files are private;
relative endpoint filenames resolve against the containing settings file.

Mutation, authorization and handover cases additionally use `cycles`: explicit
`control_manifest`, `retirement_template`, `fencing_probe` and `default_datastore`
bindings. Each cycle allocates fresh database roles and isolated control test
databases, retaining all prior generations and evidence. These test control stores
are explicitly provisioned fixture state, not production activation receipts.

The read worker settings supply the control/main connections, installation identity,
native principal, and storage bindings: committed/state/staging roots, resource,
datastore UUIDs/shares/prefixes, path-info reader and cluster identity. Existing
snapshot output filenames are replaced with fresh evidence paths. The scenario
inspects the native project-authorization switch and injects it into the Rust reader.
The current profile requires `active-authorization` and an explicit all-user `.*`
pattern; other native username patterns fail instead of being silently ignored.

Nullable-array probes additionally require `probe_placement`, an object with
`space`, `project`, and `collection` identities for an existing disposable research
hierarchy. These probes create, update and purge their own native objects. Rust
writer credentials must already be fenced. The read-only command rejects this
mutating case.

## Run and inspect

```bash
source dev/environment.sh
cargo run --locked -p xtask -- fixture verify-read-only \
  --target openbis-7.0.0 --case read-only-inventory \
  --scenario-settings "$OPENMIS_COMPATIBILITY_SETTINGS" \
  --case-report "$OPENMIS_CASE_REPORT"
```

Choose a different fresh report filename before the nullable-array run:

```bash
cargo run --locked -p xtask -- scenario roundtrip \
  --target openbis-7.0.0 --fixture-only --case nullable-array-history \
  --scenario-settings "$OPENMIS_COMPATIBILITY_SETTINGS" \
  --case-report "$OPENMIS_CASE_REPORT"
```

Run the complete registered story suite serially against its disposable fixture:

```bash
cargo test --locked -p xtask --test native-compatibility \
  -- --nocapture --test-threads=1 > "$NATIVE_TEST_LOG" 2>&1
```

Authorization cases create test users/groups through native APIs, revoke membership,
disable an identity and compare fresh native authentication with Rust authorization.
They retain native cached-session observations separately. Project-only readers see
accessible records with inaccessible reference properties omitted. Managed entity
types remain readable while protected definition writes are denied. Metadata
command execution is outside this story's scope. Rejected record writes run through
the actual durable Rust coordinator and must leave research/history/file state unchanged.
Native DSS restart registrations are checked semantically, with rotated credentials
and allocated service IDs accounted for separately from research content.

Handover tests use real SQL sessions, container generations, open file descriptors
and pending filesystem/database participants. A test-only `native-fixtures` feature
permits exercising ownership transitions before qualification exists, only when
every assessment issue is missing acceptance evidence. It rejects artifact or
catalog mismatches and records `unqualified_candidate_fixture` with no certified
capabilities. The normal activation path must reject that same empty candidate.
Interruption checkpoints stay blocked; reversals require fresh complete fences.
Negative tests retain pending work until their explicitly scoped fixture cleanup.

Native launcher PID files are archived only after the corresponding old container
is absent. Old PID numbers cannot identify a process in a fresh container namespace.
This changes fixture restart handling; the pinned Java libraries remain unchanged.

Archive and qualify a complete successful run with:

```bash
uv run --frozen python tools/compatibility_qualification.py \
  --log "$NATIVE_TEST_LOG" --profile "$CANDIDATE_PROFILE" \
  --patch-manifest "$PATCH_MANIFEST" --output "$QUALIFICATION_OUTPUT"
```

The fresh output contains seven `US1-Cxx` receipts, exact case/source/evidence copies
and SHA-256 inventories, and `core-records-profile.json`. Aggregation rejects missing
or duplicate cases, stale adapter/profile/patch identities, mixed binaries, changed
schemas and missing handover directions. The original candidate remains empty.
Use the qualified core profile for a subsequent ordinary controller activation;
it certifies only `native.records`, never the complete C01–C16 product scope.

```bash
uv run --frozen python tools/verify_qualified_handover.py \
  --qualification "$QUALIFICATION_OUTPUT" \
  --settings "$OPENMIS_COMPATIBILITY_SETTINGS" --worker "$XTASK_BINARY" \
  --output "$QUALIFIED_HANDOVER_OUTPUT"
```

This verifies the actual archived receipt hashes and compiled worker, recollects
the native assessment and uses ordinary controller activation in both directions.
Run handover cases serially on their container runtime: the exclusion proof requires
a stable inventory, and a concurrently removed container can make inspection
incomplete. Such an incomplete observation keeps admission blocked.

The binary embeds the selected candidate, patch manifest, catalog queries and
Python helpers. Each run retains these in the report's `.sources` sibling and
fresh observations in its `.evidence` sibling. Execution works outside the checkout.
Existing output paths are rejected. The candidate binds the adapter revision computed
from its sources and build inputs at compilation; the executable digest is recorded
separately. Updating a candidate revision leaves its acceptance receipts empty.

Before and after the case, the runner verifies both AS JAR copies (AS and DSS),
the DSS/AFS service JARs, pinned running worker images, and worker start times after
library installation. A version string alone cannot select the patched reference.

C01 compares five record kinds, definitions, properties, placements, relations,
history, file contents and availability. Its fixture must contain the declared value
and placement matrix; absent coverage fails explicitly. Native API downloads run
before the Rust preservation window because the native service maintains access
timestamps. The window covers the Rust reads and assessment and compares all native
tables, sequences, stored history, committed files and all three schemas.
Independent Python and production Rust catalog collectors must agree. The candidate
assessment remains `incomplete` with only `acceptance-evidence` issues; any other
issue fails the case. This avoids treating the first case as its own qualification.

The array case compares current values and full history before and after a native
update for string, integer, real and timestamp arrays containing null elements.
Cleanup is confirmed through native deletion APIs. It does not claim that its
intentional native mutations leave the whole database unchanged.

## History presentation

The pinned `ExperimentRelationshipHistoryTranslator` omits collection relationship
intervals whose sample has been purged. OpenMIS retains those stored audit intervals.
The comparator accepts this presentation difference only with independent SQL proof:
the closed interval still exists, its sample is absent from `samples_all` (including
soft-deleted rows), and its identity, subject, relation, actor and microsecond timestamps
match exactly. Every such SQL interval must occur exactly once in the Rust result.
The complete entries and proof remain under
`native_api_omissions_retained_by_openmis`. Absence from the API alone is insufficient.
Missing, duplicated or changed intervals fail regression checks.

JSON properties use canonical JSON text for comparison evidence. Exact decimal
coefficients remain intact, and numeric values remain distinct from JSON strings.
Raw observations preserve the original representations.
