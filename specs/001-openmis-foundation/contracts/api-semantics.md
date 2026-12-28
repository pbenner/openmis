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

Search filters use typed values and allowlisted fields/operators. All candidates undergo
canonical authorization and predicate validation before being returned. Do not report
unfiltered counts. Index generation/readiness is exposed; after a legacy handover, rebuild
before claiming complete results. Direct identifier lookups remain authoritative.

POST /search accepts SearchRequest with optional kinds, query, filter, sort, limit and
cursor. It is read-only and returns EntityPage directly, without an idempotency key.
An absent kinds list means all supported kinds visible to the caller. GET entity listings
reuse the same filter structure serialized as a JSON query parameter.

FilterExpression has one of these shapes:

- {kind: all or any, filters: expressions} combines a nonempty expression list.
- {kind: not, filter: expression} negates one expression.
- {kind: predicate, field, operator, value or values} evaluates one typed predicate.

Fields are id, code, name, type_code, location, or property:CODE. Maximum expression depth
is 8 and total node count is 64. Oversized, unknown or ill-typed expressions return 422.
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

SDK filter builders are typed; callers need not hand-author JSON strings. JsonText property
values deliberately carry lossless serialized JSON; convenience parsers must preserve
numeric precision rather than use a lossy default browser number conversion.

## File transfers and mutable content

Transfer creation binds principal, target entity, mode (dataset or mutable entity file),
logical path, expected length and source revision when replacing content. The server
returns a transfer ID, chunk policy and expiry. Default chunks are 8 MiB; upper bounds
are advertised. No file requires whole-payload memory buffering.

Chunk retries bind offset/index and verified content. Identical replay succeeds without
duplicating bytes; different content at the same offset conflicts. Status exposes accepted
ranges. Finalization checks completeness and invokes a durable publication operation.
Dataset registration freezes content; existing immutable dataset bytes cannot be edited
using mutable-file endpoints.

Downloads stream bytes, support byte ranges, and validate access and content revision.
The same byte ranges must be retrievable through both SDKs and both UIs.
Cancellation/expiry cleans only uncommitted staging after recovery ownership is established.

AFS directories, moves, copies, trash/restoration and snapshots preserve version-specific
native behavior and history. Their exact mappings are fixture-derived. File journals
and database participants must be recovered together; a database commit alone does not
establish completed file publication.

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
publication checks repeat between chunks; truncated streams are failures. See
[dataset-file-api.md](../../../docs/dataset-file-api.md).
