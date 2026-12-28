# Native record mutations (T042)

The versioned adapter implements native allocation, space/project creation and
description updates, research-property/metadata updates, and creation of collections,
objects/components and container datasets. Object creation covers shared, space,
project and collection placement, including the verified generated-code mode. It
accepts injected connections, authorization and publication-aware readers; it loads
no deployment paths or configuration from the process environment. Project,
collection, object and dataset-owner moves use explicit commands. Native history
integration and public dispatch remain T045/T049. Linked/physical registration
requires the storage and transfer publication work in T046/T102; these creation
variants are not exposed by the current primitive. Production write admission is
still disabled.

## Native evidence

The pinned server's actual `PermIdDAO` supplies eight UTC formatter observations.
Its executable authorization annotations and native role hierarchy supply ten
operation rules, retained in `fixtures/openbis-7.0.0/permission-observations.json`.
Those annotations are only the operation threshold: scope, capability, lifecycle,
storage and model checks are additional requirements. Physical dataset creation,
for example, has another native authorization check beyond the annotation.

`tools/native_mutation_probe.py` creates a fresh native hierarchy, captures each
creation stage, performs changed/unchanged/unset updates and checks a second actor.
It uses the native API for cleanup and compares existing research records before
and after. The pinned server digest, runner and seed digests, and observation digest
are recorded in `fixtures/manifests/native-mutations.json`. The full observations
are retained in `fixtures/openbis-7.0.0/mutation-observations.json`.

Measured details include uppercase codes, microsecond native timestamps, native
permanent-ID millisecond prefixes, selective parent timestamp touches, and version
increments only for changed persistent attributes. A space description change
updates its registration timestamp; an identical space update leaves it unchanged.
An identical project update changes its modification time without incrementing its
version. An existing property edited by another actor retains its original author
and registrator while its modification time and owning record's modifier change.
These distinctions must not be replaced with a generic application timestamp rule.

Multivalue vocabulary updates reuse native rows by ascending technical ID, updating
their positions and deleting trailing rows when the list shrinks. SAMPLE-reference
updates instead preserve rows by target identity; changing even a single reference
allocates a new property row. The pure `property_rows` planner matches the measured
transitions. Untouched properties must not be rewritten from canonical set ordering.
Changed arrays retain their row IDs; identical array updates leave property
modification timestamps unchanged, including arrays with null elements.

Native property storage uses PostgreSQL `json`, preserving the original JSON text
and exact large integers. The native API considers a formatting/key-order change
to be a changed property; an identical string leaves its timestamp unchanged.
Object metadata changes increment the entity version; identical metadata does not,
and an empty metadata map is stored as SQL null. Research property rows retain
their author/registrator on edits and receive the current actor only on insertion.
The SQL writer checks its captured property snapshot before applying any changes.

## Admission and execution

Validation locks access/membership state and the affected native rows, then checks
the public revision through the canonical reader while those locks remain held.
Visibility is checked before row-lock acquisition and repeated under the lock.
Native locks use nonblocking acquisition during control admission; waiting could
otherwise prevent an earlier operation from obtaining its decision lock.

Research writes also retain definition/vocabulary locks, serialize uniqueness
checks, lock old and newly supplied references and their placement parents, and
repeat model/permission validation before prepare. Property patches merge with
current values for complete model validation; only explicitly supplied keys are
written. Creation includes measured parent timestamp updates in its publication
scopes, so neither the new record nor an affected parent is exposed prematurely.
Unchanged references and placement parents use shared row locks. Actual targets
and parents whose timestamps change use exclusive locks. An integration regression
holds two independent object updates in one project concurrently; they no longer
block each other merely because their parents are the same.

The optional `--movements` native probe records project, collection, object and
dataset-owner changes, including descendants and both old/new parents. The writer
implements the measured ownership changes under retained locks and publishes all
affected record/query scopes. Placement plus metadata changes increment the root
version once. Objects with attached datasets cannot move into shared space;
removing their collection must satisfy the installation's dataset-type rules.
Collection moves change contained objects' project/space and identifiers while
retaining dataset collection identities. Project moves change descendant object
versions and identifiers without changing their modification timestamps or actors;
native triggers refresh derived collection search vectors. A project move also
reserves the global access scope because project grants follow the project.

Components may occupy a different project/collection from their container. Their
identifier uses the immediate container's code, including for nested components.
Native component creation starts at version 1; uncontained creation starts at 0.
Creating a nested component touches its immediate container, not the root ancestor.
Moving a container leaves its components' placements and timestamps unchanged;
moving a collection moves only the components that belong to that collection.
These distinctions are checked against archived native observations and actual
coordinator commits on copied databases.

`NativeMutationRules` is supplied by the trusted installation adapter. An unverified
default blocks automatic object-code generation and dataset registration without
a collection. The verified native configuration selects continuous codes and the
Java setting `data-set-types-with-no-experiment-needed`; only understood literal
type lists and `.*` are interpreted, while other regex expressions remain
unsupported. Shared objects cannot own datasets under any setting. The fixture
selects its observed `true`/`.*` settings explicitly. Runtime configuration
assessment and production worker wiring remain later tasks.

Sequence previews only read native sequence state. The coordinator persists chosen
identifiers, participants and publication scopes before `apply_in` consumes those
sequences. Allocation and validation proofs bind the original backend/transaction
and retained locks. Rolling back past validation or allocation invalidates the
proof, including rollback to a savepoint in the same top-level transaction.
Sequence advances themselves are native nontransactional effects and may leave gaps
after a failed operation.

The adapter never commits. The coordinator performs prepare/decision/resolution,
result verification and publication. Current integration uses a fixture adapter;
the public result DTOs, history and production worker handlers remain later tasks.
The publication scopes use the same record/query names as the canonical reader;
automatic creator grants additionally reserve the global access scope.

Receipt validation now runs before participant preparation as well as when writing
the immutable decision. This was corrected after an invalid fixture receipt left
an undecided prepared transaction. The selected incident was durably aborted and
resolved through the same active coordinator; its record and successful resolution
log are `artifacts/acceptance/t042-invalid-result-incident.json` and
`.cache/logs/t042-fixture-incident-abort.log`. Malformed identities and oversized
receipts now roll back cleanly. The explicit `fixture-abort` maintenance suite is
restricted to a selected active copied-database fixture and is not an unattended
test target or production recovery command.

## Reproduction and limits

`tools/native_mutation_fixture.py` takes explicit absolute reference configuration,
control manifest and output paths. It copies all three native databases into the
separate private control cluster and provisions restricted generation roles with
a separate schema owner. Dumps and credentials remain private. Java services are
configured only for the originals. This is native-schema adapter acceptance, not
application handover certification. Fixture-created rows are retained in the copies.

Run the integration using `tools/control_fixture.py test --suite native-organization`
with the reference/control inputs and both `--participant-env-file` and
`--native-env-file` pointing to the private fixture environments. The test verifies
actual prepare/commit, unpublished-read rejection, replay before validation, stale
public revisions, native attribution/version behavior, current-identity expiry
before prepare, automatic creator grants, hidden-lock non-disclosure and savepoint
invalidation. It asserts no prepared native work remains after these scenarios.
It also verifies collection/object/container creation, all object property kinds,
placement and generated codes, uniqueness conflicts, frozen parents, research
updates, last-minute model changes and malformed/oversized receipt rejection.
Movement coverage includes combined metadata changes, no-op destinations, old/new
parent freezing, locked implicit descendants, late owner changes, configuration
rejections, nested/cross-scope containment and project relocation with abort/replay.
The current bounded primitive rejects operations exceeding 4,096 related identities
and refuses affected protected/deleted records or unverified model behavior.

`--suite property-storage` requires the copied-native environment. Its changes
roll back, including temporary assignment data used to exercise collection and
dataset property tables. Native sequences can advance. The separate `coordinator`
suite requires participant credentials and a fresh explicit `--storage-test-root`;
it covers database and filesystem commit/abort and retry behavior.

`--suite identifiers` runs five allocation groups against the original isolated
reference; only native sequence state advances. `cargo test -p openmis-compatibility
--test mutation-permissions` runs the four pure operation/code groups. Current
scoped results are recorded in `artifacts/acceptance/t042.json`. Story-level native
round trips, history integration and production admission remain separate gates;
these checks do not certify full compatibility.

T043 adds coordinated semantic references and parent–child provenance using these
same mutation primitives. See [Native relations](native-relations.md) for native
identities, cycle/freeze rules, publication and the extended integration coverage.
