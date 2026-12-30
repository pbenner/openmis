# Public API Semantics

Version: OpenMIS API v1. The machine-readable operation catalog is [openapi.json](openapi.json).
The metadata model interchange JSON schema is [model-bundle.schema.json](model-bundle.schema.json).
All browser, desktop, Python and Rust clients use this same contract.

## Coverage and evolution

Every operationId has a public typed Python sync/async and Rust async/blocking method.
Graphical clients may specialize presentation but may not require undocumented endpoints.
Host service management and database credential fencing are operator actions, not arbitrary
remote-command API capabilities. Handover endpoints coordinate and verify the process.

The server advertises contract major/minor, supported operations and compatibility capabilities.
Clients reject unsupported required versions/variants explicitly. Additive optional fields may
be ignored by older clients; unknown required discriminants or model capabilities cannot be
silently coerced. Breaking public changes require a new major and migration documentation.

## Authentication and authorization

Identity responses preserve native email text verbatim, including empty strings and
historical non-address values. The native system account may have an empty email.
Create/update requests accept a valid email address or explicit null; they do not
normalize existing native profile values during reads.

- Browser: same-origin secure HttpOnly cookie session with CSRF protection on mutations.
- Desktop and SDK: bearer session obtained through the configured authentication adapter.
  Tokens are not logged or stored in browser local storage.
- Existing identities, groups and scope rules remain authoritative. Re-evaluate effective
  permissions at request time and immediately before committing a mutation.
- Deny access to records, relationship targets and file contents consistently. Search
  counts, previews, validation errors and operation results must not reveal hidden records.
- Operations are visible to their initiating principal and authorized administrators.
  Replays recheck current authorization before returning recorded response contents.
- Authentication/session routes use the exceptions documented in OpenAPI; they must not
  leak authentication credentials into operation histories or payload logs.

Cookie sessions use `__Host-openmis` with `Secure`, `HttpOnly`, `SameSite=Lax`,
`Path=/` and no `Domain`. Cookie issuance and OIDC completion require the configured
exact `Origin`; completion also requires a short-lived `__Host-openmis-login` binding
cookie created at challenge initiation. OIDC `provider_response` contains exactly
`state` and `code`. Challenges are single-use, including failed exchanges after claim.
Cookie issuance and inspection return `X-CSRF-Token`; clients send it with `Origin`
on mutations. A cookie credential cannot be used as a bearer token or vice versa;
ambiguous or duplicate credentials are rejected. Authentication responses use `no-store`.

Refresh atomically rotates the session credential and CSRF secret, invalidating the
old credential across all processes. It retains the original absolute expiry, bounded
by native identity expiry. Only successful new bearer issuance/rotation returns
`access_token`; inspection never returns it. Reauthentication is required to extend
the login lifetime. Session inspection and protected requests recheck the current
provider binding, native identity validity and native permissions. Session state and
pending login challenges live only in the separate control database; session credentials
are stored as standard SHA-256 digests, and consumed challenge secrets are erased.

## Wire values and updates

Identifiers and revisions are opaque strings. Native integer and exact numeric property
values use decimal strings inside discriminated typed values. Boolean, text, structured JSON,
date and timestamp values retain their source meaning. Timestamps carry an explicit offset.
Unknown required value kinds are errors, never text coercions. Native real values additionally preserve
`NaN`, `Infinity`, and `-Infinity` as exact strings under `kind: real`; they are not
JSON numbers and must never become null. Arrays may contain literal null members,
which remain distinct from an unset property and from a JSON-valued `"null"` string.
For native `REAL`/`ARRAY_REAL`, finite decimal strings are normalized to the native
IEEE binary64 value and its Java 21 decimal representation, including signed zero,
underflow and overflow. This native numeric meaning is explicit; it does not apply
to integer values or JSON text, which must retain their exact precision. Native
`INTEGER`/`ARRAY_INTEGER` writes are restricted to signed 64-bit values. A timestamp
write must not silently truncate fractional seconds that the selected native profile
cannot represent through its verified write path.
These cases were verified through the pinned native API during T040. Native create
normalization treats empty scalar text and empty arrays as unset; OpenMIS must not
silently erase a caller's distinction between explicit empty and unset intent.
Native mutation adapters must verify whether the requested distinction is representable,
preserve it when verified, and otherwise return an explicit validation/compatibility
error. Existing stored empty values are preserved on reads.


For updates, absent means unchanged; null means remove/unset only where the model permits it.
Native 7.x arrays and multivalued assignments preserve ordering and cardinality semantics.
Both SDKs and browser forms must distinguish empty string, empty list, null and absence.
Model definitions control uniqueness, reference targets, units, validation and generated fields.

GET responses for editable resources provide an ETag/revision. Updates and deletion-like
operations require If-Match, checked against locked canonical state. The body revision and
header must not conflict. Collection creation uses model/type revisions in its request or
validated model capabilities; a preview application binds to its recorded model revision.

Canonical record revisions include native values, placement and lifecycle state,
related native relationship rows and incoming object references, definitions and
publication versions. Modification timestamps and numeric row versions alone are
insufficient. Related-state fingerprints are bounded and use normalized timestamps;
they do not expose related identifiers or bypass relation authorization. Changes to
reference properties publish both the edited record and affected reference targets.
Mutation validation reads the full canonical revision in the same native transaction
that retains the authorization and record locks. Once current authorization is
established, a stale revision produces 412 before current-state lifecycle guards are
evaluated; a current revision does not bypass those guards. Missing If-Match produces
428 at HTTP admission. Locked worker rejection is reported as a failed Operation
carrying the corresponding problem status, even when admission returned 202.

When metadata preview services are enabled and OpenMIS owns the installation,
`get_capabilities.model_revision` gives an instance administrator the current native
metadata fingerprint for `PreviewModelRequest.expected_model_revision`. It is empty
when this observation is unavailable in the active capability/permission scope.
Preview creation performs its own fresh comparison. `If-Match` on preview application
is the ETag returned by `get_model_preview`; the application body retains the preview's
source revision and observed native revision. Installed-model revisions describe the
last published application and must not be used as evidence that later native changes
did not occur.

## Durable mutations and retries

Durable mutations accept Idempotency-Key and return HTTP 202 with an Operation and a
status location. Completion is polled by operation ID; 202 means accepted, not committed.
The initiating endpoint and operationId determine the typed result documented by the
contract. No client infers success from loss of the HTTP connection.

Keys are unique within installation and principal. Identity includes operation, target,
normalized payload and preconditions. Same key/same intent returns the original operation;
same key/different intent returns 409. Validate the existing key before treating a stale
precondition as a new request. Keep pending operations until resolved. Retain complete
response bodies for at least 7 days and a non-reusable key/result-identity tombstone until
installation decommissioning; a pruned response does not authorize re-execution. A completed
operation with a pruned result sets result_pruned=true and returns result_identity instead
of result. SDK helpers expose that state explicitly and do not fabricate an empty result.

Client retries are allowed for reads and same-key operations, with bounded exponential
backoff and Retry-After. They must not transparently replay an unkeyed mutation. A
completed operation's result is returned only after all durable participants resolve.
An unknown commit outcome remains recovering; it is not a failed operation to recreate.

Cancellation can stop uncommitted work. After an irreversible commit decision, cancellation
returns a clear too-late outcome and the operation continues to its recorded decision.
Cancellation does not promise rollback of an acknowledged change.

`cancel_operation` returns its own durable registration receipt and status location.
Its `operation_status` result identifies the original operation and its state when the
request was recorded. Completion of this registration receipt means that cancellation
was recorded; clients continue polling the original operation for `cancelled`, which
is published only after every participant has verified ABORT cleanup. Registration
serializes with the original commit decision. Repeating the same key returns the
same registration receipt even after its original revision became stale. A fresh
request after any durable decision returns `cancellation_too_late` (409).

Operation lists use acceptance time followed by operation ID as their stable order.
Their opaque cursors bind the principal, current administrator scope, state filter
and page limit and expire after 15 minutes. A page and its `has_more` indicator include
only currently visible operations; hidden candidates cannot produce an empty continuation
page. A query that cannot establish a visible page within its work budget returns a
retryable capacity error. Pagination is a live view, not a transaction-wide snapshot.

## Errors

Use application/problem+json with machine-readable code and trace_id and optional
field_errors carrying path, code and message. Do not expose SQL, credentials or private
record details in the response.

| HTTP status | Meaning |
| --- | --- |
| 400 | Malformed request or invalid cursor |
| 401 | Missing or expired authentication |
| 403 | Authenticated identity lacks the requested action |
| 404 | Record absent or not visible to the caller |
| 409 | Idempotency mismatch, model conflict or incompatible operation state |
| 412 | Stale resource/model revision |
| 422 | Invalid typed value, model semantics or required capability |
| 428 | Required revision precondition missing |
| 429 | Rate/concurrency budget reached; include retry guidance |
| 503 | Installation transitioning, recovery barrier or dependency unavailable |

Asynchronous operations store a typed problem on failure. A failed operation does not
become successful merely because the HTTP polling request returned 200.

## Listing and search

Default page size 50, maximum 200. Cursors are opaque and bound to the query, stable sort,
installation and relevant index generation. Use a unique tie-breaker; invalid cursors
return 400. Pagination guarantees no duplicate row within a fixed test dataset, not a
long-lived snapshot across unrelated concurrent mutations.

Catalog lists sort by immutable release ID; installed-model lists sort by model ID.
Application history sorts by decision time and application ID. Their cursors also bind
the principal, page size, optional model filter and relevant publication revision.
Catalog installation or activation that changes this view invalidates continuation
with `stale_cursor` (409); restart from the first page. Catalog availability and
application history describe published control-store facts, not an independent native
compatibility certification.

Search filters use typed values and allowlisted fields/operators. All candidates undergo
canonical authorization and predicate validation before being returned. Do not report
unfiltered counts. Index generation/readiness is exposed; after a legacy handover, rebuild
before claiming complete results. Direct identifier lookups remain authoritative.

POST /search accepts SearchRequest with optional kinds, query, filter, sort, limit and
cursor. It is read-only and returns EntityPage directly, without an idempotency key.
An absent kinds list means all supported kinds visible to the caller. GET entity listings
reuse the same filter structure serialized as a JSON query parameter.
The listing `sort` parameter is a percent-encoded JSON array with the same terms
as SearchRequest. `type_code` and `location` combine with `filters` as ANDed text
equality predicates. Indexed pages include `index_status`; ready pages also carry
the opaque `index_generation`. A rebuilding/unavailable page has no items or next
cursor and must not be interpreted as a complete empty search. Direct identifier
lookup does not require a ready index. Queries must fit the 8192-byte serialized
cursor scope, including the installation/route identity, before candidate reads.
The optional `query` is a case-sensitive substring over ID and scalar text, multiline
text, hyperlink and XML values. It does not search reference targets, JSON internals,
private storage paths or inferred labels. Typed predicates handle the other value kinds.

FilterExpression has one of these shapes:

- {kind: all or any, filters: expressions} combines a nonempty expression list.
- {kind: not, filter: expression} negates one expression.
- {kind: predicate, field, operator, value or values} evaluates one typed predicate.

Fields are id, code, name, type_code, location, or property:CODE. Maximum expression depth
is 8 and total node count is 64. Oversized, unknown or ill-typed expressions return 422.
`name` means the canonical `display_name`; it is absent when that optional value is
absent. `location` means the canonical placement's immediate `parent_id`; shared
placement has no such value, while explicit null placement retains explicit null.
Neither field invents labels or exposes private physical paths.
Operators eq, ne, lt, lte, gt, gte, contains and starts_with take one typed value; in takes
a nonempty values list; is_set and is_null take neither. Ordering requires compatible
numeric/date/time types. contains and starts_with operate on textual scalars with
case-sensitive substring/prefix semantics. Unsupported operator/type combinations fail.

An absent property makes ordinary comparisons false, including ne; is_set is true for
a present non-null property, and is_null is true only for an explicitly null property.
Logical not can invert those results. A type without an otherwise valid requested property
has an absent property; an unknown property code is a validation error. Array equality
uses the native ordering semantics and requires compatible element kinds. Sort fields
are allowlisted, asc/desc is explicit, and the server appends an ID tie-breaker.

The default sort is ID ascending. Repeated sort fields, array, JSON and object-reference
sort values are rejected. Reference values are reader-dependent after access redaction;
their private target IDs must not determine a public ordering. Scalar sorting uses exact numeric/instant comparisons and
case-sensitive Unicode text order. Ascending order puts absent values before explicit
null, then non-null values; descending reverses that order. ID ascending is appended
when absent, with entity kind as a final disambiguator for equal IDs across kinds.
Numeric comparisons do not round through machine floating point. Real values have
the canonical order negative infinity, finite values, positive infinity, then NaN;
NaN equals itself. JSON equality ignores object member order, compares JSON numbers
exactly by numeric value, and preserves array order and JSON null as data.

Opaque search continuations retain the last projection identity and source revision
within an index generation, instead of copying potentially large property values
into a cursor. Resolving a changed or removed anchor or a different index generation
returns `stale_cursor` (409). Query/principal/installation mismatches remain 400.
Every resumed page still rechecks canonical access and predicates.

SDK filter builders are typed; callers need not hand-author JSON strings. JsonText property
values deliberately carry lossless serialized JSON; convenience parsers must preserve
numeric precision rather than use a lossy default browser number conversion.

## File transfers and mutable content

Transfer creation binds principal, target entity, mode (dataset or mutable entity file),
logical path, expected length and source revision when replacing content. The server
returns a transfer ID, chunk policy and expiry. Default chunks are 8 MiB; upper bounds
are advertised. No file requires whole-payload memory buffering.

Transfer manifests fix file order, keys, relative paths, lengths and the exact optional
dataset process context. `Transfer.revision` identifies this immutable manifest;
accepted-chunk progress does not change it. Finalization submits that revision.
A same-key retry returns the original transfer and expiry; changes to any identity
field conflict. Empty files have zero chunks but still require a whole-file checksum.
Creation and cancellation return HTTP 202 operation receipts. Reservation creation is
atomic with its typed completed receipt; replay returns that original reservation even
when current GET status has advanced. Current native visibility is required on every
replay, without reapplying a successfully consumed replacement revision. Transfer GET's
ETag identifies the immutable manifest for cancellation/finalization; chunk-list ETags
and opaque cursors additionally bind the observed progress version. New accepted chunks
invalidate old progress cursors. Finalization requires the same manifest revision in
If-Match and the typed request body before durable queue submission.

Global chunk indices are contiguous across files in submitted order, and each file's
last chunk may be shorter. Reject path aliases and file/directory prefix conflicts
before creating staging artifacts; preserve Unicode codepoints without normalization.
Structurally valid creation requests with invalid paths, duplicate keys/paths or
invalid target values return `invalid_transfer_manifest` (422). Malformed JSON,
unknown fields (including link targets), and arrays exceeding the wire schema's
10,000-file bound return 400 before manifest admission. Neither rejection creates
staged bytes or publishes native resources.

Chunk retries bind offset/index and verified content. Identical replay succeeds without
duplicating bytes; different content at the same offset conflicts. Status exposes accepted
ranges. Finalization checks completeness and invokes a durable publication operation.
Dataset registration freezes content; existing immutable dataset bytes cannot be edited
using mutable-file endpoints.

Downloads stream bytes, support byte ranges, and validate access and content revision.
Mutable-file downloads accept the current `EntityFile.version` or a captured
`SnapshotEntry.file_version`. A specified version never falls back to current bytes.
The response's strong ETag and `X-Content-SHA256` describe the selected bytes;
`If-Range` compares that ETag; a mismatch ignores the range and returns the complete
selected representation (200), never a partial response from another version.
Reads pin one open file handle, use bounded chunks,
and recheck the session and current native owner access throughout streaming.
An already-open descriptor may finish its original bytes while that exact file's
same-owner replacement is unpublished or recovering. This exception is bound to the
immutable admitted replacement intent. It does not expose a new version, bypass
access/definition barriers, or apply to another file or a cross-owner move. Fresh
downloads and metadata reads continue to obey the ordinary publication barriers.
Snapshot metadata remains readable with unavailable storage, while downloading
missing or altered captured bytes fails explicitly. Metadata listings do not hash
every file; captured-version downloads verify the selected object's checksum before
streaming. Byte verification for staging and publication remains mandatory.
The same byte ranges must be retrievable through both SDKs and both UIs.
Cancellation/expiry cleans only uncommitted staging after recovery ownership is established.

AFS directories, moves, copies, trash/restoration and snapshots preserve version-specific
native behavior and history. Their exact mappings are fixture-derived. File journals
and database participants must be recovered together; a database commit alone does not
establish completed file publication.
Every mutable-file write is queued as typed logical intent. The worker rechecks native
write permission, source revisions and placement under retained locks; acceptance
is not completion. An identical idempotency key resolves its original operation before
checking a now-stale file revision, while receipt access still requires current permissions.
Moves and restoration retain the identities of surviving filesystem objects. Copies
allocate new identities and start without OpenMIS-only annotations. Native trash
directory merges retire consumed directory identities and return the surviving trash
directory; colliding children retain their individual identities and native renamed paths.
Restore distinguishes an omitted destination parent (the native original parent) from
an explicit null parent (owner root). Permanent purge requires a trashed source.

The 7.0.0 AFS reference stores per-file snapshots and filesystem facts, not per-file
descriptions or named owner-level snapshot groups. OpenMIS descriptions, structured
file annotations and snapshot-group labels/manifests live in the separate control
store and are visible only in OpenMIS. Group creation coordinates the native
per-file snapshot copies with its manifest; it adds no native database objects.
Keep OpenMIS annotation/operation attribution distinct from native file attribution.
`EntityFile.description`, `metadata` (JSON text) and `annotation_modified` are
OpenMIS-only fields, absent when no annotation exists. `modified` continues to describe
native file attribution. An annotation edit changes the resource revision while leaving
the native content version unchanged. Its completed receipt uses the same durable
annotation timestamp as subsequent reads, including after recovery and replay.
A file revision covers that file's binding, native metadata and annotation revision;
a directory revision additionally covers its descendants. Sibling changes invalidate
owner pagination but do not invalidate an unrelated individual file's precondition.
Directory revisions and directory content-version tokens cover object metadata and
tree structure, excluding directory modification times that child effects update during
publication. File timestamps remain part of file versions. The complete storage
preimage still pins observed directory timestamps for native collision naming and
admission. A sealed merge receipt leaves the directory's not-yet-known modification
timestamp null; a subsequent GET reports the observed native timestamp with the same
structural revision. New staged directories and copies have known timestamps before
decision and return those exact values.
Authorization and publication freshness are always checked independently.
Snapshot creation uses the owner's file-list ETag as its `If-Match` precondition and
captures active regular files in the registered mutable-file tree. Snapshot labels
never change native file attribution or the native database schema.
A snapshot group's `created` field is control-store
attribution; its completed receipt uses exactly the stored operation revision and durable
decision timestamp, including after recovery or an idempotent retry.
Deleting a snapshot group requires its current revision and retires the OpenMIS group
atomically with the operation receipt. Its immutable manifest and deletion attribution
remain for audit. This does not purge native per-file snapshots or active content;
the deletion result has `target_type: "snapshot"` and `purged: false`. Retired groups
are absent from ordinary snapshot reads and listings. Native retained versions continue
to follow the native file's move/trash/purge lifecycle.
An already-known captured version token remains usable after group retirement while
its exact native bytes and current authorization remain available. Retiring a label
does not revoke native file access or erase a retained version.
A whole-file purge follows native AFS behavior and removes that file's retained
versions as well. A named OpenMIS group does not make those native bytes immune to
purge. Its immutable control-store manifest remains auditable, but downloading a
removed version fails explicitly without substituting current bytes. The public API
does not provide an individual-version purge operation; a version selector on a
file-purge request is rejected rather than ignored.
The native FILES dataset records its creation and ownership, but subsequent file
operations do not necessarily append database history or identify a per-file actor.
Missing native attribution remains null. Revisions and snapshot-version tokens are
opaque; a local-time filename is not an authoritative UTC timestamp or version counter.

## Supplied metadata models, processes and proposal review

Use [the normative terminology](../spec.md#terminology). A **data model** combines a workflow
and its node-level metadata. A **metadata model** supplies reusable definitions for those
bindings. Technical identifiers map to these concepts as follows:

| Contract identifier | Product meaning |
| --- | --- |
| `ProcessDefinition`, `/processes` | Versioned workflow and node-level metadata bindings; together with the referenced metadata definitions, represents the data model |
| `ProcessStep`, `depends_on` | Workflow node and its predecessor edges |
| `ProcessTypeRef`, `ProcessPropertyRef`, `inputs`, `outputs`, `required_properties` | Metadata bindings at a workflow node |
| `SchemaCatalogEntry`, `schema_release_id`, `/schema-catalog` | Supplied metadata model revision and its catalog |
| `SchemaProposal`, `/schema-proposals` | Proposed addition or change to reusable metadata definitions |
| `ModelBundle`, `/models`, `preview_model`, `apply_model_preview` | Metadata model definitions, their native installation state, and their activation workflow |

JSON schemas describe the wire format; the database schema describes storage. Existing
technical identifiers retain their spelling, while descriptions and UI labels use the
product terms above. A metadata model bundle contains reusable definitions, not the
complete research workflow composition.

The catalog is supplied by the product pipeline. Stewards use its entries to define and
publish process revisions or to draft extensions. The catalog/process/proposal APIs share
all ordinary authorization, revision and retry rules. Public clients cannot create a trusted
catalog approval, select their own reviewer authority, or set a proposal's approval state.

A proposal editor may generate a candidate declarative bundle, but it stays inactive.
The review-package endpoint exports evidence for external submission; it does not post to
a repository. Review checks accept evidence references, verify them against authoritative
source maintainers and exact revisions, and record the result. For BAM-based changes,
local administrator approval is insufficient. See [schema-governance.md](schema-governance.md).

Process publication validates the workflow graph and explicit metadata bindings at every
node, resolves pinned approved metadata definitions, and disallows hidden source-definition
changes. Published revisions are immutable; updates create a new draft. The same operations
are callable in Python and Rust and presented in both graphical clients.

Publishing a process definition makes the composed data model available for guided work.
It does not start a research workflow or schedule its nodes. Durable API operations and
server jobs govern persistence and recovery; they are not research workflow execution.

## Metadata model bundle and preview contract

PreviewModelRequest resolves a supplied catalog entry or an approved proposal; it no longer
accepts an arbitrary raw bundle as an activation source. The server obtains the exact trusted
artifact and review policy from that source. Validate the bundle JSON schema and independent
semantic inventory before issuing a usable preview. Resolve dependencies, declared/effective ancestry, global property identity,
assignments, vocabularies and required behaviors; reject skipped definitions. Preserve
raw metadata for provenance without declaring unknown behavior supported.

Preview output identifies additions, no-ops, changes, affected records, blocking conflicts,
required capabilities, source identity and expected current model revision. Applying
rechecks that revision, source-maintainer approval, candidate digest, base revisions and
local activation permission. A stale preview or stale approval requires renewed validation
and, when content/base changed, renewed review; no local role can override the source gate. Installation is all-or-nothing at the canonical metadata boundary.

Pin BAM v0.20.0 / datamodel/v0 and its immutable revision from research.md. v1 is a distinct
generation. The DEFAULT_EXPERIMENT.date_range_validation reference must resolve to verified
equivalent behavior; a successful JSON export alone is not a compatibility test.

## Contract acceptance

JSON schema validity and endpoint existence are necessary but insufficient. For every operation,
run success, validation, authorization and declared conflict/retry cases through each SDK.
Compare results with the pinned openBIS 7.0.0 reference. Test large numbers,
null/absence, arrays/JSON, Unicode, inherited properties and protected/internal types.

## Compatibility management

Compatibility reports, assessment requests and handover state require current native
instance administrator permission. Assessment uses registered local collectors; the
public API accepts neither observations nor host paths/commands. Reports are immutable
historical observations and cannot establish current write ownership.

Handover creation requires local initial-generation enrollment and a persisted report
reference. `advance` records an operator request; its completed operation receipt does
not mean the handover is complete. Submitted evidence remains unverified notes, and
abort leaves admission closed. Effects and operation receipts commit atomically in the
control database, including during a legacy turn. Physical activation always belongs
to the trusted local controller and repeats verification. See
[management-api.md](../../../docs/management-api.md) for runtime and replay behavior.

Existing dataset-file pages include native directory flags, nullable unknown sizes and
an explicit storage availability view. An empty listing alone does not establish that
unavailable content is empty. File IDs bind the dataset and full logical path; they
are not credentials or host paths. Ranged downloads identify the whole pinned file
with a strong content ETag and `X-Content-SHA256`. Session/native permission and
publication checks repeat before and after each bounded output frame (at most 1 MiB,
assembled from storage reads of at most 64 KiB). A failed check discards that frame;
truncated streams are failures. See
[dataset-file-api.md](../../../docs/dataset-file-api.md).

Process list pages sort by immutable process ID. Their opaque cursors bind the caller,
route, page size and current process/access/workspace publication view; changes require
pagination to restart. Only authorized workflows contribute to items and `has_more`.
A bounded scan that cannot determine the next authorized item returns a retryable
capacity problem without a continuation token. Workflow pages are limited to 8 MiB;
draft request bodies are limited to 4 MiB, or the configured HTTP limit if smaller.

Process creation, editing and publication return durable operation receipts. Resource
GETs supply a strong ETag; PATCH and publish require that revision in `If-Match`.
Publish additionally requires the same `expected_draft_revision` in its strict body.
Editing a published process creates a new draft while retaining the last published
revision. Pending proposal references are allowed for draft preview and prevent
publication, including when a proposal has been reviewed but is still referenced as a
proposal rather than an approved catalog release. Historical process reads and operation
results require access to both the current and requested historical workspaces.

Proposal pages contain complete candidate bundles and sort by immutable proposal ID.
Their cursors bind the caller, page size and access/proposal publication view. Detail
and page responses are bounded by 72 MiB, and review-package responses by 192 MiB;
use smaller page limits when working with large candidates. Review-package GET is an
offline JSON attachment and does not create an external contribution or message.
Proposal draft requests allow up to 72 MiB and review-check requests up to 512 KiB,
subject to the configured HTTP limit. Large proposal operation receipts remain pollable:
they allow a 76 MiB public response and a separately bounded retained control row.
With proposal services attached, operation list pages use the same 76 MiB response limit.

`GET /schema-proposals/{id}?revision=...` selects an immutable resource revision for
audit. `If-Match` addresses that resource revision for edits and review checks; the
check body's `candidate_revision` must also match the current exact content/bases.
Changes to the proposal title or rationale preserve candidate identity. Candidate changes clear
approval evidence. Source outages record unavailable observations without approving
activation. Idempotent retries of past checks return historical facts, which cannot
authorize a changed candidate. Current source verification remains an activation gate.

## Guided record submissions

`CreateEntityRequest.process_context` and `UpdateEntityRequest.process_context` are
optional, non-null `ProcessSubmissionContext` objects. They select `process_id`, the
exact immutable `process_revision`, `node_id`, `binding_role` (`input` or `output`),
and one `binding` (`ProcessTypeRef`). The revision is a published snapshot, not an
implicit latest draft or a catalog version string. The selected binding must occur
in that node's corresponding input/output array and use a release pinned by that
process revision. The path kind and created/current canonical type must match it.
Only collections, objects and datasets accept guided context; spaces/projects and
file-only operations do not. Node IDs are scoped to the selected process revision.

Clients offer guided submission only when `get_capabilities.features` includes
`process_submission_context/1`. A server without assembled enforcement rejects a
supplied context with `unsupported_process_context` (422), before queue admission.
It must never strip the context and perform an ordinary write. The feature remains
unadvertised until the server commit-boundary implementation is available. The wire
contract alone is not evidence that guided mutation support is implemented.

Omitting context preserves ordinary native create/update semantics and authorization.
It neither unbinds historical submissions nor imposes an old process's constraints on
an ordinary native operation. Context alone is not a record update: an update must
also contain a native editable field. Existing absent/null/empty property semantics
and conditional revisions remain unchanged. No process data may be smuggled through
`metadata`, `native_metadata`, a native property, or an added legacy column.

For a guided write, the server resolves the published snapshot and exact source
releases, rechecks access to both process workspace and target record/placement, and
requires the resulting record to belong to the process workspace. Project workspaces
require that project; space workspaces permit that space and its projects. A shared
record has no matching process workspace and cannot be guided through these scoped
processes. Dataset workspace follows its authorized canonical owner. Moving a record
is checked against its resulting placement. `responsible_roles` is workflow guidance,
not a grant or an authorization override. Missing and inaccessible context resources
produce the same non-disclosing `process_context_unavailable` error.

The full resulting record must satisfy current native constraints, the selected
approved metadata definitions and all node `required_properties` for that exact type
binding. An omitted patch property is read from the locked current record; explicit
null or a native-normalized unset value cannot satisfy a required field. Verified
generated values are checked in the resulting canonical state, rather than demanding
an editable value from the client. Proposed/inactive definitions and incompatible
current native definitions cannot be used. Using approved definitions that are already
usable in the native model does not request a fresh external source review; a review
provider outage or explicit withdrawal of that previously approved release does not
disable a published process pinned to it. New submissions and finalization of already
staged dataset registrations remain permitted when their ordinary checks pass. Preserve
the pinned catalog artifact and original approval/provenance; metadata additions or
changes still require current source-maintainer approval. Permission, placement, source
activation and relevant native definition changes invalidate an earlier observation. Checks run again
under the canonical mutation/publication guards before the durable commit decision;
an unavailable validator fails closed. Errors identify authorized field paths without
revealing hidden records. Native constraints cannot be relaxed by a workflow.

The entire context is part of request/idempotency identity. The same key and identical
context replay the original operation; changing any context field with that key is a
conflict. A completed guided operation means both its canonical record and an immutable
control-store `Process submission` record were published. The latter records the exact
process/node/binding, canonical entity identity and resulting revision, operation,
actor and time. One operation/entity pair has at most one such record. Recovery follows
the durable decision and cannot repeat native writes or duplicate this publication.
Rejected, cancelled or unresolved operations have no published successful submission.
An in-flight intent may exist in the control journal without being a successful binding.

Historical submissions remain pinned after workflow edits, catalog upgrades and native
handback. They are OpenMIS provenance: canonical entity/history endpoints keep their
native meaning and no native history entry is invented. Context does not create a
workflow execution, require predecessor completion, schedule a task or add research
record relationships. Workflow dependencies and native provenance edges remain distinct.

For file-backed dataset creation, the `dataset_registration` variant of `TransferTarget`
accepts the same optional context. It is fixed when staging begins and participates in
transfer identity. Authorization and all guided requirements are checked again at final
registration; uploading bytes is not a successful process submission. File-only and
replacement transfer variants reject context. Transfer completion cannot substitute a
different process revision or node. The same feature gate applies to registration.

Guided-context problems use the following codes, either as a direct rejection or in
a failed durable operation's `error`; accepting a job does not establish that its
context is valid:

| Code | Problem status | Meaning |
| --- | --- | --- |
| `unsupported_process_context` | 422 | The available operation lacks guided enforcement; no ordinary fallback |
| `process_context_unavailable` | 404 | The selected published process/revision/node is missing or inaccessible |
| `invalid_process_context` | 422 | An authorized selection conflicts with the declared binding, record kind/type or resulting workspace |
| `process_context_incompatible` | 422 | Selected approved metadata cannot be used with the current native model |
| `validation_failed` | 422 | Authorized field errors describe unmet process-required or native constraints |

Existing idempotency conflicts, conditional revision failures, authorization failures
and capacity/unavailability errors keep their common API meanings. No new operationId
is introduced by this optional contract extension.
