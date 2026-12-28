# Native research relations

T043 distinguishes semantic references, stored in native property rows, from
object/object and dataset/dataset `PARENT_CHILD` provenance edges. Workflow
dependencies and containment are separate concepts. Dataset container membership
is not returned as parent–child provenance.

The domain rules validate shape and reference membership. The versioned adapter
loads current definitions, permissions, placement and lifecycle state, then applies
the change through a coordinator participant. It adds no tables or columns to the
native databases. Public HTTP dispatch and native history integration remain
T049 and T045 respectively; these primitives do not enable production writes.

## Native evidence and identities

`fixtures/manifests/native-relations.json` records the pinned 7.0.0 native API probe,
its archived runner and dependency sources, and their hashes. Its 18 observations
include four rejected self-links/cycles. Temporary probe records were removed and
the original research records and relations were preserved.

Semantic relation IDs identify the actual native property row:
`rel1-sc-<id>`, `rel1-so-<id>` and `rel1-sd-<id>` identify collection, object and
dataset property rows. Object provenance uses `rel1-po-<id>` with the native
sample relationship sequence. Dataset provenance has no independent native row
ID and uses `rel1-pd-<parent>-<child>-<relationship-type>` instead. The type ID is
resolved from the verified `PARENT_CHILD` definition, never assumed to equal a
particular integer. Deleted property/sample-edge IDs are not reused. A recreated
dataset edge has the same composite identity and a new revision.

Both endpoints' modification timestamps and actors change when provenance is
created or removed; their native entity versions and registration times do not.
Sample-edge modification time uses database transaction time. Dataset edges use a
wall-clock timestamp corresponding to the measured Hibernate timestamp-version
behavior. Parent/child and container/component freeze flags retain their native
meaning; the relevant specific flag applies together with the overall frozen flag.

## Reads and writes

Lists support direction and relation-kind filters with bounded keyset pagination.
They check both endpoints' visibility and bind cursors to the principal, root,
filters and publication generation. Revisions combine native state and only the
relevant record/access/definition publication versions. Timestamp normalization
makes list/detail revisions independent of the database session timezone.

Selection is repeated under a publication permit and checked again before return.
The lookahead is protected too. Incoming property references use all three owner
query domains, so a property edit on another owner invalidates the cursor. Response
size, scan count and elapsed time have explicit bounds; exhaustion returns an
error rather than an incomplete page represented as complete.

Creation validates fresh locked state. Removal requires the current relation
revision. Semantic edits use the same complete-property validation and native row
allocation/reuse rules as research updates, preserving other reference members.
Both single-valued and multivalued references retain their native cardinality.
Unknown, protected or unavailable model behavior blocks the affected write.

Provenance permits an authorized native update through either endpoint; both must
remain readable. It retains endpoint, access and definition locks, checks native
freeze restrictions, and detects cycles through live provenance edges. A
nonblocking table lock serializes graph DML for that native entity kind through
the durable decision, including deletions. This conservative lock prevents cycles
formed by concurrent individually valid edits. Reachability is bounded at 65,536
distinct nodes and also by the participant's statement deadline. Larger or
unverified graphs are rejected; concurrent graph work can return busy and retry.

The coordinator persists allocations and scopes before effects, then prepares,
decides, resolves and publishes. Before prepare, the adapter rechecks identity,
permissions, model revisions, endpoint state, the edge and graph reachability.
Rolling back past validation invalidates the plan. Callers must use the coordinator;
the native adapter never commits independently.

The resource API treats a fresh request to create an existing relation as a
conflict, and removal of a missing relation as not found. This differs from native
list-update commands' duplicate-add/absent-remove no-ops; it does not invent a
second relation or an unrelated property overwrite. Same-key retries return the
original durable operation before these new-request checks.

## Verification

- `relation-rules` covers pure shape, cardinality/member preservation and ID parsing.
- `tools/control_fixture.py test --suite relations`, with the original native
  fixture and its `--oracle-evidence` seed observations, covers actual native
  relation reads, list/detail revisions, filters, pagination, stale cursors,
  publication failures, budgets and different session timezones.
- `--suite native-organization`, with explicit participant and copied-native
  environment files, covers actual coordinated object/dataset provenance and
  semantic-reference edits. It checks creation/removal, cycle/self-link rejection,
  native attribution and unchanged versions, protected/internal types, cardinality,
  reference types, stale revisions, freeze guards, graph contention, publication,
  replay and expiry-induced abort. It leaves no prepared native work.

All three semantic property-table mappings share the verified research-property
writer. T042's rollback-only property-storage suite exercises collection, object
and dataset property storage, including references. The T043 committed relation
scenarios exercise object semantic references and both provenance families.
Metadata-model activation remains a separate feature and is not simulated by
mutating the original native definitions here.

Results are recorded in `artifacts/acceptance/t043.json`. Native history, lifecycle,
handover, transport wiring and full compatibility certification remain later gates.
