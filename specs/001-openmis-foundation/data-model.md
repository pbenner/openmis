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
| Snapshot | id, owner, label, file-version manifest, attribution | Existing snapshot rules; immutable references to versioned bytes |
| Relation | id, kind, source, target, property code when applicable | Semantic reference differs from provenance edge; validate cardinality/types |
| History entry | native identity, entity, actor, time, change, provenance | Preserve native entries; append native-compatible change history |
| Identity/group/grant | native identity, memberships, role, scope, validity | Configured effective authorization, not merely a role-name check |

Record lifecycle states map to the native target; they are not replaced with a guessed
universal enum. Deletion/restoration and dataset archive transitions require differential
tests, including restrictions on linked or protected records.

Materials are removed from the active 7.x entity model. Residual pre-7.x material state
is preserved untouched and blocks compatibility preflight; OpenMIS does not silently
migrate it or expose a fictitious supported material endpoint.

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
| Transfer | id, principal, owner entity, chunks, size, staging location, operation | No visible committed content until publication completes |
| Search projection | entity ID, typed searchable fields, source revision, index generation | Rebuildable; never authoritative for permission decisions |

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
