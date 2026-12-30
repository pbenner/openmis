# Client and UI Contracts

This is the Phase 1 client design contract. Typed SDKs, desktop packages, browser workflows
and locally installed SDK checks are now implemented through T138. Complete native
four-client conformance and release qualification remain T139–T150; consult
[implementation status](../implementation-status.md) for measured scope.

Use [the normative terminology](../spec.md#terminology) in every client: **Data models**
combine workflows with their associated metadata, **Workflow** identifies their nodes and dependencies,
and **Metadata models** identifies reusable definitions supplied by BAM and other providers.
The process editor exposes each node's metadata bindings. The technical `/processes` API
stores these compositions as process definitions; its name does not change the product term.

Clients follow [the architecture/configuration contract](configuration.md). Rust/Python
constructors receive explicit endpoints and options; independent clients cannot share
hidden process-global settings. Browser endpoint/bootstrap settings and desktop profiles
are selected at runtime without rebuilding assets. Desktop preferences/cache and packaged
resources use platform/package directory APIs with documented overrides; installed clients
must not depend on the source checkout or launch working directory. Q04/Q05/Q08 are required
client acceptance evidence alongside operation conformance.

## One operation catalog

[openapi.json](openapi.json) defines 96 public operations across 74 paths under /api/v1.
Every operationId maps to an identically named method on each of:

- Rust openmis-client: Client (async) and blocking::Client (opt-in blocking feature).
- Python openmis: AsyncClient and Client, with typed request/response models and py.typed.
- Browser and Linux UI transports: the same public operations and error semantics.

The service enforces all authorization and native rules. Clients never contact the
database directly. Full API means parity with supported OpenMIS operations, including
administration; existing pybis/openBIS wire compatibility is not promised.

| Domain | Required method names |
| --- | --- |
| service | `get_health`, `get_capabilities` |
| auth | `list_auth_providers`, `create_session`, `complete_session`, `get_session`, `delete_session`, `refresh_session` |
| entities | `search_entities`, `list_entities`, `create_entity`, `get_entity`, `update_entity`, `delete_entity`, `restore_entity`, `change_entity_lifecycle` |
| relations | `list_relations`, `create_relation`, `delete_relation` |
| history | `list_history` |
| metadata model definitions and activation | `list_entity_types`, `get_entity_type`, `list_property_definitions`, `get_property_definition`, `list_vocabularies`, `get_vocabulary`, `list_vocabulary_terms`, `list_models`, `get_model`, `export_model_bundle`, `preview_model`, `get_model_preview`, `apply_model_preview`, `list_model_applications` |
| metadata model catalog | `list_schema_catalog`, `get_schema_release` |
| data model composition | `list_processes`, `create_process`, `get_process`, `update_process`, `get_process_revision`, `publish_process` |
| metadata model proposals | `list_schema_proposals`, `create_schema_proposal`, `get_schema_proposal`, `update_schema_proposal`, `export_schema_review_package`, `check_schema_proposal_review` |
| access | `list_identities`, `create_identity`, `get_identity`, `update_identity`, `delete_identity`, `list_groups`, `create_group`, `get_group`, `update_group`, `delete_group`, `list_memberships`, `create_membership`, `delete_membership`, `list_roles`, `list_grants`, `create_grant`, `delete_grant` |
| compatibility | `get_compatibility`, `create_compatibility_assessment`, `create_handover`, `get_handover`, `update_handover` |
| operations | `list_operations`, `get_operation`, `cancel_operation` |
| files | `list_dataset_files`, `download_dataset_file`, `list_entity_files`, `create_directory`, `get_entity_file`, `update_entity_file`, `trash_entity_file`, `download_entity_file`, `move_entity_file`, `copy_entity_file`, `restore_entity_file`, `purge_entity_file`, `list_snapshots`, `create_snapshot`, `get_snapshot`, `delete_snapshot`, `list_snapshot_entries` |
| transfers | `create_transfer`, `get_transfer`, `cancel_transfer`, `list_transfer_chunks`, `put_transfer_chunk`, `finalize_transfer` |

SDK generation or handwritten wrappers may organize these into namespaces, but the
documented operationId-to-method mapping must remain complete and machine-checkable.
Metadata type/property/vocabulary mutations use preview_model and apply_model_preview only
with a supplied approved catalog entry or verified source-approved proposal. Stewards start
with the supplied catalog and process editor; package preparation is a product responsibility.
BAM extensions require BAM maintainers' exact-revision approval. Read-only catalog endpoints,
local administrator privileges and direct SDK calls do not permit unreviewed mutation paths.
See [schema-governance.md](schema-governance.md).

get_schema_release returns the prepared definitions as well as their catalog manifest,
so process design does not require prior native installation. get_schema_proposal accepts
an optional resource revision for retained audit snapshots; historical approval cannot
authorize activation of a superseded candidate.

## Typed SDK surface

Illustrative signatures specify interfaces, not implementation bodies:

```rust
async fn get_entity(&self, kind: EntityKind, id: &str) -> Result<Entity>;
async fn create_entity(&self, kind: EntityKind, body: CreateEntityRequest,
    options: MutationOptions) -> Result<Operation>;
async fn update_entity(&self, kind: EntityKind, id: &str, body: UpdateEntityRequest,
    options: ConditionalMutationOptions) -> Result<Operation>;
async fn get_operation(&self, id: &str) -> Result<Operation>;
async fn wait_operation(&self, id: &str, options: WaitOptions) -> Result<OperationResult>;
async fn put_transfer_chunk(&self, transfer_id: &str, index: &str,
    body: impl AsyncRead + Send, length: u64, sha256: &str) -> Result<()>;
async fn download_dataset_file(&self, dataset_id: &str, file_id: &str,
    range: Option<ByteRange>) -> Result<DownloadStream>;
```

The blocking variants use the same names, std::io::Read for upload streams, and an owned
streaming reader for downloads. They must not block an async runtime thread; document
that callers choose the async client inside async applications.

```python
Client.search_entities(body: SearchRequest) -> EntityPage
Client.get_entity(kind: EntityKind, entity_id: str) -> Entity
Client.create_entity(kind: EntityKind, body: CreateEntityRequest,
    *, idempotency_key: str) -> Operation
Client.update_entity(kind: EntityKind, entity_id: str, body: UpdateEntityRequest,
    *, idempotency_key: str, if_match: str) -> Operation
Client.get_operation(operation_id: str) -> Operation
Client.wait_operation(operation_id: str, *, timeout: float) -> OperationResult
Client.put_transfer_chunk(transfer_id: str, index: str, body: BinaryIO,
    *, length: int, sha256: str) -> None
Client.download_dataset_file(dataset_id: str, file_id: str,
    *, byte_range: ByteRange | None = None) -> ContextManager[DownloadStream]
```

AsyncClient has corresponding awaitable methods, asynchronous streams and async context
managers. List responses expose items and page metadata; iterate_all helpers preserve
filters and cursors. No helper silently collects an unbounded result set or file.

MutationOptions carries idempotency_key. ConditionalMutationOptions also requires
if_match. API-native operation methods return acceptance promptly; wait_operation is an
explicit convenience with cancellation and timeout. Timing out does not cancel the
server operation or authorize a new idempotency key.

Operation.result is a discriminated object with kind and value. Value is the named typed
resource from OpenAPI; callers must match the discriminator before accessing fields.
The result exists only for completed operations. On failure, raise/return a typed problem
retaining code, trace_id, field_errors, HTTP status and operation ID. A pruned completed
response exposes result_pruned and result_identity; report ResultPruned with that identity
rather than invent a result or repeat the mutation.

## Values, revisions and retries

IDs, revisions, offsets and native large numbers remain wire strings. Python may offer
explicit int/Decimal conversion and Rust may offer checked numeric parsing, but wire
serialization must preserve exact meaning. Structured JSON properties use exact JSON
text in the typed json variant to avoid numeric truncation in browser JavaScript.

Lossless SDK JSON helpers must preserve number lexemes or decode them to exact numeric types;
ordinary float-based JSON parsing is not a round-trip guarantee.

Both SDKs distinguish absent values from null, empty string and empty arrays. They expose
unknown required discriminants/capabilities as a typed UnsupportedVariant error. Forward
compatible optional fields may be ignored; unknown required semantics never become text.

Follow [api-semantics.md](api-semantics.md) for stale revisions, idempotency, authorization,
pagination, response retention and errors. Reuse pooled HTTP clients. Set explicit
timeouts and bounded retry budgets; automatic retries preserve the original key, payload
and preconditions. Recheck capability major version at session establishment.

## Files and transfer helpers

Transfer creation is a durable operation. Poll it, then use result.value.id as the
transfer ID. The server supplies each file's first_chunk_index and chunk_count within
one global index sequence. Every chunk is at most 8 MiB; a file's final chunk may be
shorter. Empty files have zero chunks. Chunks never span files.

All clients stream PUT /transfers/{transfer_id}/chunks/{index}, including required length
and checksum. Browser transports supply a fixed-size slice and let the user agent set
Content-Length; JavaScript must not try to set that forbidden header directly.
Received-chunk listing supplies resumable progress. Finalize only after the
manifest is complete and submit all complete-file checksums. Finalization produces an
Operation whose completed Transfer lists published_resources. A raw chunk success does
not mean a dataset or AFS file was published.

Browser uploads read bounded slices. Linux uses native Rust streams and approved local
file selections; neither copies a complete file into WASM or across the desktop bridge.
Support range downloads, cancellation before commit, truthful too-late cancellation and
explicit transfer expiry. Immutable dataset content and mutable AFS paths remain distinct.

## Shared browser and Linux screen routes

One Leptos CSR/WASM UI supplies browser and Linux desktop routes. Tauri bundles the same
static assets; native integrations are limited to server profiles, approved file selection,
stream transport, OS credential storage and desktop window behavior.

| Route | Screen and public contract |
| --- | --- |
| /login | Provider selection, configured login challenge, mapped identity |
| / | Workspace overview, available scopes and actionable empty state |
| /records/:kind | Authorized list/search; stable filters, paging and index readiness |
| /records/:kind/:id | Record details, relationships, history, datasets and AFS files |
| /records/:kind/new | Model-driven create form and durable save progress |
| /records/:kind/:id/edit | Model-driven edit with revision conflict reconciliation |
| /schemata | Supplied metadata model catalog, source versions and maintainers; no model-code installation task |
| /processes | Data models: process definitions with workflows and bindings to supplied metadata models |
| /processes/:id | Data model editor: workflow nodes/dependencies, metadata bindings at every node, roles and pinned revisions |
| /schema-proposals/:id | Metadata model changes: inactive extension draft, source-review package, evidence and decision status |
| /models | Metadata model activation status and application history |
| /models/preview/:id | Approved-source diff, review evidence, affected records and gated activation |
| /access | Identities, groups, memberships, roles and grants for authorized users |
| /compatibility | Certified target/report, blockers and capability assessment |
| /handovers/:id | Required operator steps, evidence and verified transition state |
| /operations/:id | Accepted/recovering/completed/failed status and typed result |
| /transfers/:id | Chunk progress, resume/cancel and durable publication status |

Deep links use the same semantic route in both clients; desktop server profile determines
the installation. All UI actions use documented operations, and role-based visibility
never replaces server enforcement. Forms retain recoverable input, render field-level
errors, and expose explicit loading, empty, success and conflict states.

Linux targets x86-64 Ubuntu 22.04/24.04 and Debian 12, X11/Wayland, with .deb and AppImage
distribution built on the oldest supported baseline. Model-driven keyboard navigation,
visible focus, labeled inputs and 200% zoom must work in both browser and WebKitGTK.
Offline mutation and native mobile interfaces are outside this design.

## Client acceptance and parity

The implementation must supply the following evidence; these checks have not run:

1. Extract all 96 operationIds and compare them with documented public methods in Rust
   async/blocking and Python sync/async. Missing coverage fails the release gate.
2. Run success, validation, access-denial and applicable revision/conflict/retry cases
   through all four SDK surfaces against the same seeded service.
3. Exercise large integers, decimal strings, JSON/arrays, Unicode, dates, missing/null,
   references and inherited model fields without value changes.
4. Verify repeated identical mutations, mismatched keys, crashes, lost responses,
   pruned receipts, polling timeouts and too-late cancellation.
5. Stream 10 GiB files and ranges with bounded payload buffering, interrupted/resumed
   chunks, checksum failures and native file publication recovery.
6. Run every shared UI scenario in browser and the packaged Linux application, including
   file dialogs, keyboard/zoom behavior, login expiry and revision conflicts.
7. Verify supplied metadata model discovery, data model composition through process definitions,
   and proposal review through all clients. Show workflow structure and the metadata bindings
   of every node separately from reusable definitions. Reject local approval,
   forged/wrong-authority evidence, stale revisions and
   direct API bypasses; preserve existing published processes on catalog updates.
8. Test the initial openBIS 7.0.0 fixture and the defined multi-replica workload. Endpoint
   presence or a successful JSON schema validation is not evidence of compatibility.

SDK API references and examples are generated/published with the same contract version.
Breaking changes require a new major and migration guidance.

