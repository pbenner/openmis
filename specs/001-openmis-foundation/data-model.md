# Logical Entities and Storage Mapping: OpenMIS Foundation

This document describes OpenMIS software entities and their storage mapping. The product
term **data model** means a research workflow together with its node-level metadata,
as defined in [the normative terminology](spec.md#terminology). The Spec Kit filename
data-model.md does not narrow that product meaning to database entities.

This is an adapter contract, not a migration proposal. Physical legacy
tables, sequences, triggers and layout must be inventoried from the checksum-pinned
release bundle, its bundled sources/installer, and the isolated native installation in
research.md. The required behavioral reference is
`openbis-7.0.0-openmis-null-array-history-1`, identified by the
[patch manifest](../../fixtures/manifests/openbis-7.0.0-null-array-history.json).
Its Java-only fix leaves the native schema and stored values unchanged. Record the
upstream bundle digest, patch ID and effective server digest through the installation's
release manifest and selected patched profile; retain the distinction from unpatched
observations. An unverified Git tag
association is not a verified source commit. Never create the following logical names
as new legacy tables.

## Ownership and identities

- Canonical research metadata, effective permissions and native history remain in the
  existing openBIS databases. Preserve permanent identifiers, codes, native ID allocation,
  null/empty distinctions, lifecycle flags, timestamps and attribution.
- Existing storage remains authoritative for committed dataset and entity-file content.
- A separate openmis_control database owns sessions, operation coordination, model source
  provenance, staging metadata and rebuildable search projections.
- API identifiers are opaque strings. Native numeric IDs are never JavaScript numbers.
  Internal database keys are not inferred from user-facing codes.
- Omitted update properties mean unchanged; explicit null means unset where the source
  model permits it. Exact integer/real values use strings in typed wire values.

## Canonical entities

| Entity | Core fields | Relationships / validation |
| --- | --- | --- |
| Space | id, code, description, revision, attribution | Existing scope rules; unique code semantics from target |
| Project | id, space, code, description, revision | Preserve scoped grants and valid ownership |
| Collection/experiment | id, project, type, properties, lifecycle | Model rules; associated objects, datasets and entity files |
| Object/sample | id, code, placement, type, properties, revision | Shared/space/project/collection placement; references and provenance |
| Dataset | id, type, properties, owner, storage identity, status | Immutable registered content; owner and archive semantics from target |
| Entity file/directory | id, owner, logical path, storage reference, version, status | Mutable AFS rules; parent directory, history, trash and snapshots |
| Native file snapshot | owner, source logical path, opaque native name, bytes | Per-file AFS copy; no native group label or invented attribution |
| OpenMIS snapshot group | id, owner, label, file-version manifest, attribution | Control-only immutable manifest of captured native file versions |
| Relation | id, kind, source, target, property code when applicable | Semantic reference differs from provenance edge; validate cardinality/types |
| History entry | native identity, entity, actor, time, change, provenance | Preserve native entries; append native-compatible change history |
| Identity/group/grant | native identity, memberships, role, scope, validity | Configured effective authorization, not merely a role-name check |

Record lifecycle states map to the native target; they are not replaced with a guessed
universal enum. Deletion/restoration and dataset archive transitions require differential
tests, including restrictions on linked or protected records.

Materials are removed from the active 7.x entity model. Residual pre-7.x material state
is preserved untouched and blocks compatibility preflight; OpenMIS does not silently
migrate it or expose a fictitious supported material endpoint.

File lifecycle and content availability are independent domain facts. A missing
storage object does not become an active empty file or erase its trash status.
Version tokens are opaque adapter observations, not counters derived from modification
timestamps. Snapshot manifests preserve exact file-version references; availability
must still be checked when reading a version after native changes or purge. The
[7.0.0 file reference](../../docs/files-development.md) records the verified per-file
snapshot layout and differing file/directory copy effects. Native metadata and named
owner-level snapshot mappings must not be invented. Per-file descriptions and
structured annotations, plus labels and manifests for owner-level snapshot groups,
are OpenMIS extensions stored only in the control database. Native snapshots remain
per-file copies in the unchanged AFS layout; this storage separation was explicitly
confirmed by the user on 2026-12-29. Group creation coordinates those copies
with the manifest. Clients distinguish OpenMIS annotations and their attribution
from native file facts. Those annotations and labels do not appear in openBIS.

Native AFS creation registers an internal FILES dataset and its ownership history.
The verified subsequent file/snapshot operations leave its database history and
modifier unchanged. Preserve that absence of a per-file native author; OpenMIS
operation auditing must not be presented as native history.

## Metadata model entities

| Entity | Fields | Rules |
| --- | --- | --- |
| Metadata model bundle | format version, package ID, generation, release, source commit, adapter version | Immutable definitions; explicit dependencies and required capabilities; workflow composition is separate |
| Entity type | kind, code, descriptions, ancestry, generated behavior, metadata | Stable namespaced identity; protected/internal semantics preserved |
| Property definition | code, datatype, multiplicity, unit, reference/vocabulary target, metadata | Global definition distinct from per-type assignment |
| Property assignment | owner type, property code, required, section/order/visibility | Inherits property multiplicity; ancestry and override provenance retained |
| Vocabulary/term | code, labels, description, official status, ordinal, URL metadata | Stable identity; reject removing terms in use |
| Behavior reference | identity, validation/dynamic/generation kind, source, required capability | Resolve to verified equivalent rule; never execute arbitrary bundle code |
| Metadata model preview | approved catalog/proposal source, current revision, changes, impacts, blockers, expiry | Applying rechecks source approval and live revision |
| Metadata model application | source, actor, operation, decided/applied time, native revision | Provenance becomes applied only after canonical commit is confirmed |

The bundle JSON schema is contracts/model-bundle.schema.json. Semantic validation additionally
checks dependency cycles, duplicate codes in their actual namespaces, reference resolution,
type-specific fields, ancestry and all required behavioral capabilities.

For BAM v0, compare independent source inventory against exported and normalized definitions.
Store both declared ancestry and effective assignments. Preserve JSON, array and multivalued
semantics supported by the target. An unknown required semantic blocks installation.
In particular, DEFAULT_EXPERIMENT.date_range_validation must have verified equivalent
behavior in both applications before the BAM baseline can pass.

## Catalog, processes and review

A research data model is the logical composition of a process definition revision and
the metadata definitions that it references. The process definition stores the workflow
graph and bindings; catalog releases supply immutable reusable metadata definitions.
This composition does not require another mutable copy or a separate data-model table.

| Entity | Fields | Rules |
| --- | --- | --- |
| Metadata model catalog entry | provider, source repository/revision, digest, generation, compatibility, authority policy | Product-supplied; verified source baseline; not steward-authored packaging |
| Data model (logical composition) | process definition revision and resolved metadata model revisions | Complete workflow and metadata at each node; derived from the pinned components |
| Process definition | id, workspace, purpose, revision, pinned catalog entries, workflow nodes and bindings | Draft/published; published revision immutable |
| Process step (workflow node) | id, instructions, roles, input/output type refs, required existing properties, predecessor steps | Explicit metadata bindings resolve to approved definitions; empty bindings are permitted |
| Metadata model proposal | id, revision, bases, candidate bundle/digest, rationale, derived authorities, status | Pending definitions never become active; base/content edits invalidate approval |
| Review evidence | authority, reviewer, decision, exact digest/bases, source reference, verification/policy revision | Verified by trusted source integration, not asserted by caller |

Approval covers candidate_revision and digest, not a mutable review-status ETag. Resource
revision changes on review metadata updates; candidate_revision changes only with candidate
content or bases. This prevents a review-status refresh from invalidating its own approval.
Approved extensions become new immutable catalog entries with their verified review lineage;
existing published process references are never rewritten.

Provider withdrawal does not invalidate an approved release snapshot already pinned
by a published process. Such processes remain usable for new submissions, including
staged dataset registration, while existing records and audit evidence remain readable.
Current native compatibility and access checks still apply. New metadata definition
changes require their own current source-maintainer approval.

These records live in the control store; native research records and metadata definitions
retain openBIS compatibility. Process drafts may preview proposed additions, but publication
requires approved references. Each step's inputs, outputs and required_properties define
its metadata bindings; depends_on defines workflow edges. A workflow dependency is distinct
from an openBIS relationship between research records. Ordinary data model composition
does not change reusable metadata definitions or schedule execution of research steps.

Proposal transitions, activation gates and source lineage rules are defined in
[the governance contract](contracts/schema-governance.md). A local extension of BAM retains
BAM review obligations. Catalog/source approval and compatibility are independent gates;
both must pass before model activation. Source metadata in a bundle is not approval proof.

## OpenMIS operational records

These records exist only in the control store.

| Record | Essential fields | Invariant |
| --- | --- | --- |
| Installation | id, release manifest, active family, epoch, mode | Only a verified family can admit writes |
| Session | id, mapped identity, expiry, provider, revocation state | Authorization rechecked for each operation |
| Operation | id, principal, idempotency key, request identity, targets, state, result | Unique key per installation/principal; no duplicate execution |
| Participant | operation, resource, transaction ID, preparation/resolution state | Prepared state must be resolved from durable decision |
| Decision | operation, commit/abort, decided time, fencing epoch | Immutable after recording; durable before participant resolution |
| Job | operation, owner lease, epoch, attempt, progress | Reclaimable; lost ownership prevents further publication |
| Process submission | process revision, node, binding role, metadata type binding, entity, entity revision, operation, actor, time | Immutable control-only provenance; exact published process snapshot; unique operation/entity; published atomically with a completed guided mutation |
| File annotation | file identity, owner, revision, description, structured metadata, operation, actor, time | Control-only revision history; omitted fields unchanged; published with the completed operation; current native authorization is still required |
| Snapshot group | id, owner, label, immutable version manifest, operation, actor, time | Control-only label and attribution; private storage references never appear in public responses; missing retained bytes remain unavailable |
| Snapshot group deletion | group, captured group revision, operation, actor, time | Immutable control-only retirement; ordinary group reads exclude it; original manifest and native per-file history remain intact |
| Transfer | id, principal, idempotency key, immutable manifest/revision, owner entity, chunks, size, private staging key/resource, expiry, progress, operation, process context | No visible committed content until publication completes; manifest identity never changes |
| Search projection | entity ID, typed searchable fields, source revision, index generation | Rebuildable; never authoritative for permission decisions |

Snapshot group entries retain their captured logical paths and file identities. Private
references bind the exact retained native object version and storage/owner scope.
Resolution may follow snapshot relocation within that owner, but must not substitute
current content or a recreated object with identical bytes. A missing version, changed
storage binding or different owner scope is reported unavailable.

Migration `0029_file_extensions.sql` stores immutable annotation events, their current
heads, sealed operation intents and immutable snapshot manifests. It changes no native
schema or filesystem sidecar. Publication inserts these records in the same control
transaction that completes the operation and releases its read barriers. OpenMIS
attribution uses the operation principal and durable decision timestamp. Native file
modification time and native authorship remain separate facts.
Migration `0030_snapshot_deletions.sql` appends immutable group retirement records.
The publisher records retirement in the same transaction as the completed deletion
receipt. Abort, stale revision, wrong owner and missing intent leave the group visible;
recovery consumes the sealed intent and exact decision timestamp. Native bytes and
catalog rows are unchanged by this control-only operation.

Guided record requests carry an optional `ProcessSubmissionContext`; its wire fields and
commit-boundary rules are defined in [guided record submissions](contracts/api-semantics.md#guided-record-submissions).
A process submission is a historical record of an explicit guided write, not a workflow
execution or an implicit constraint on later ordinary native edits. It adds no legacy
table, column, property or history entry. Omission does not delete historical provenance.

Request identity includes target, canonical payload and relevant preconditions. Completed
idempotency keys retain a minimal durable tombstone; expiry of large response bodies must
not make an old key reusable. Reusing a key with different intent is a conflict.

## Mutation state machine

```text
accepted -> preparing -> prepared -> commit_decided -> committing -> completed
    |           |           |
    +-----------+-----------+-> abort_decided -> aborting -> failed/cancelled

Any interrupted nonterminal state -> recovering -> the recorded decision's outcome.
No transition from commit_decided to aborted is allowed.
```

1. Persist the operation, allocated target identifiers and participants before effects.
2. Acquire resource locks and validate permissions, revision tokens and active family epoch.
   For metadata model activation, verify exact source-maintainer approval and proposal/base identity
   again before the irreversible commit decision.
3. Stage file content durably; prepare participating legacy database transactions.
4. When every participant can commit, persist COMMIT in an ordinary control-store
   transaction, together with the intended result identity. Otherwise persist ABORT.
5. Resolve database and storage participants idempotently; keep affected resources behind
   publication barriers while resolution is incomplete.
6. Mark completed and return the recorded result only after all participants resolve.

Recovery inspects durable participant states and PostgreSQL prepared transactions. It must
never infer failure merely from a disconnected request. Only the fenced coordinator owner
may decide or resolve an operation; after a durable decision, all recoverers follow it.
Multi-resource prepare time is short; bulk bytes are staged beforehand.

This design guarantees a single decided outcome and no success before publication, not
instantaneous visibility to arbitrary external SQL readers. External writers/readers that
bypass the supported handover/service contract are not active during OpenMIS ownership.

## Transfers and mutable file states

created -> uploading -> staged -> publication operation -> committed.
Before a commit decision, cancellation or expiry can terminate staging.

Chunk index/offset, total size and established-library checksum verification bind retries
to identical content. Duplicate identical chunks are no-ops; different bytes conflict.
Finalization is a normal coordinated operation. Once commit is decided, cancellation reports
that it is too late rather than pretending to undo it.

AFS rename/move/delete/copy/snapshot operations preserve target-specific file-version,
trash and history behavior. A storage journal must survive crashes before/after each rename,
metadata commit and cleanup. Original services never receive a root containing unresolved
OpenMIS publication work. Immutable dataset bytes are never edited through AFS endpoints.

## Handover state machine

```text
legacy_active -> draining_legacy -> legacy_fenced -> openmis_verifying -> openmis_active
openmis_active -> draining_openmis -> openmis_fenced -> legacy_verifying -> legacy_active
```

An interrupted transition stays write-disabled until operator evidence is verified.
The outgoing application's service restart policy, credentials, residual sessions, writable
mounts and background mutators must all be fenced. PostgreSQL advisory locks and an OpenMIS
epoch alone cannot fence an unmodified openBIS process. All prepared transactions, queues
and storage journals must be resolved before transferring ownership.

## Authorization and consistency checks

- Resolve existing configured identity matching, group membership and scope semantics.
- Recheck permissions before commit and on each file request; never authorize solely from
  stale search projections or a cached session's role list.
- Compare revision tokens within the locked transaction; stale updates return conflict
  without committing any change. Tokens reflect the full native mutable state.
- Keep internal types/assignments protected according to each release, including cases
  where an instance administrator still may not modify them.
- Outbox/search work becomes eligible only for completed operations, and index generations
  are invalidated after legacy activity. Rebuild readiness is explicit.
