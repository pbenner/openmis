# Shared UI foundation

The Leptos WASM package contains login, the workspace overview, operation lists,
operation status, compatibility assessments, handover guidance and supplied metadata-model
inspection, data-model composition, inactive metadata extension proposals and metadata
activation, status and history. It uses the
public authentication, capabilities, operation, management, catalog, process and proposal
APIs together with guided research records, typed search, file management and transfers. The Linux
desktop will bundle this same UI and supply its native transport; its executable and
packaging are still T120–T124 work.

`ui::transport` owns explicit endpoint construction, typed wire boundaries, session CSRF
state and the public operation methods used by these screens. Each client owns its own
endpoint and transport. `ui::browser` implements same-origin fetch with HttpOnly cookies,
bounded streamed responses (normally 8 MiB), eight active requests and a normal 15-second
network deadline. Catalog-release detail, activated-bundle export and application-history pages use
64 MiB/60 seconds. Complete proposal reads use
72 MiB; review packages use 192 MiB; proposal mutation receipts use 76 MiB, each with a
120-second network deadline. Operation inspection/list/cancellation responses use 76 MiB
only after capability negotiation advertises proposal support; session clearing removes
that allowance. This matches the server's artifact and receipt bounds. These portable
operation limits are owned by `ResponseBudget`; ordinary catalog lists retain 8 MiB. Both declared length and
actual streamed bytes are checked, and native transports must enforce the same limits. Drops
and deadlines abort pending fetches. It never follows API redirects or automatically
retries mutations. Future native transports implement the same interface and keep bearer
credentials in the trusted native bridge.

`ui::state` owns route interpretation, capability negotiation and session generations.
Authentication changes invalidate outstanding screen requests. Late replies cannot restore
data after logout or expiry. The UI accepts API major 1 and hides actions absent from the
server catalog. Backend authorization remains authoritative. OIDC state is bound to the
tab's saved challenge; callback query parameters are removed from history before completion.
PKCE, nonce, provider mapping and authoritative state verification remain server responsibilities.
LDAP credential forms clear the password on submission. Browser bearer tokens are not accepted
or stored in the shared session view.

The operation page polls at two-second intervals, for at most 30 minutes and 900 requests,
and offers explicit refresh. It distinguishes pending, recovering, committed, cancelled,
failed and pruned outcomes. Cancellation retains its original key/revision after an uncertain
response and polls the original operation; completing registration is not cleanup success.
Terminal status removes outdated pending messages. A network failure never creates a new
mutation. There are labeled controls, a skip link, visible focus, live status messages,
reduced-motion styling and layouts usable at 200% zoom.

`/schemata` lists supplied metadata-model releases with their provider, source repository,
source revision, version, generation, maintainers, approval basis and availability. Its
opaque page cursor is used only for the current catalog query. Refresh restarts the list.
`/schemata/{id}` loads the complete immutable prepared artifact without activating it.
Capabilities gate both screens; current backend permissions remain authoritative. Failed
refreshes remove earlier content, and late responses cannot repopulate a signed-out view.

The definition browser searches types, properties, assignments, vocabularies, terms and
behavior references. A small presentation index refers into one shared immutable release;
only 25 definition rows render at a time. Links follow exact namespace/type identities.
Every definition has readable key fields and an on-demand complete JSON inspection that
preserves translations, source metadata, constraints, ancestry and null/empty distinctions.
An absent referenced definition is shown as missing from this release. Source-provided
text is escaped; only credential-free HTTPS repository URLs become external links.
Inspecting a release does not establish native compatibility or approve an extension.

`/processes` lists accessible data models. `/processes/new` and `/processes/{id}` edit a
process definition: its name, purpose, existing space/project identifier, pinned metadata
releases, workflow nodes, instructions, responsibilities, predecessors, inputs, outputs and
additional required fields. Source-required fields cannot be weakened. Responsibilities
describe the workflow and do not assign access permissions. Workspace selection currently
uses public workspace identities; guided workspace browsing and creation are available
through the record workspace screens. The server checks actual workspace grants for every save.

Metadata types come only from explicitly pinned approved catalog releases. Search shows
at most 100 type choices, ambiguous code/kind references are excluded, and conflicting or
incomplete property definitions produce an error. A per-editor cache admits at most 64
releases and 128 MiB of serialized artifacts; this is an artifact budget, not a measured
total memory guarantee. Unpinning requires first removing a release's node bindings.
Refreshing the catalog cannot upgrade a pin. Changes to a release's active status are
allowed, while changed content under the same immutable identity is rejected.

All stored input/output/required-property references remain inspectable, including those
whose definitions are unavailable or pending source review. Pending proposal references are
retained and prevent publication. The editor does not implement a workflow execution engine,
prepare metadata packages or submit source changes. Workflow edits require no source approval.

Draft saves and publication use permanent idempotency keys and exact revision preconditions.
An uncertain reply locks the captured intent and offers a retry with the same key and payload.
A known pending receipt is polled every two seconds, up to 30 minutes/900 checks, with explicit
refresh thereafter. Only a completed matching process result shows a save/publication success.
Pruned or inconsistent results require inspection of the recorded operation before further
changes. Validation, conflict and failed-operation responses retain entered text and bindings.
On success the editor keeps its inputs, records the new revision and replaces a new-process
URL with the durable identity. Further edits remove the earlier success notice. This state
lasts for the mounted page; after closing it, inspect Operations before repeating a save.

Publication requires the exact saved draft and no pending proposals. Later edits produce a
new draft while preserving the previous published revision. Explicit revision selection uses
`/processes/{id}/revisions/{revision}` and renders a read-only historical view. The current and
published revisions can also be inspected in a new tab without discarding local edits.

`/schema-proposals` lists one complete candidate per page. Its editor starts from an
explicit supplied baseline, retains every source definition, and never requires a steward
to prepare an upstream package. Structured controls add flat types, properties and their
assignments, vocabularies, terms and typed object relationships. New properties expand
through existing C3 descendants. Existing labels, descriptions and declared requiredness
can be edited; inherited requiredness is edited at its declaration. Unsupported structural
changes (such as arbitrary ancestry rewrites or source programs) have no implicit fallback.
Search and 25-row definition pages retain access to every candidate definition; reference
pickers show up to 100 matches and support search. Definition inspection exposes the full
preserved JSON. Unapplied definition edits must be applied or explicitly discarded before
saving, changing the selection, or adding another definition.

Candidate changes set the inventory method to `proposed-declarative-source`. The retained
provenance identifies the baseline, not evidence that upstream released the edit. New source
locations identify the logical exported `openmis-schema-review-package.json` artifact, not
an installation path. The supplied-catalog constructor rejects this marker. Verified source
review, independently checked inventory, technical validation and native compatibility
remain separate requirements; neither this marker nor browser validation grants them.

Proposal saving and review verification share durable receipt handling with process saves.
Exact payload, resource revision and idempotency key survive uncertain replies for the
mounted page. Pending, failed, pruned and completed receipts remain distinct. Downloads
contain the exact saved proposal, contribution artifact, diff and source instructions;
a concurrent revision mismatch blocks the download. Downloading never submits a source
change. Source-review links are submitted only for server verification, with the exact
candidate revision. Decisions, authority IDs, source repository, reviewer, evidence URI,
verification state, policy revision, candidate identity and reviewed baselines are displayed
as server observations. No local approval control exists. Title/rationale edits preserve
candidate identity; candidate-content changes require new source review. Pending definitions
remain inactive, including after a source approval is recorded.

Historical proposal URLs use the opaque audit revision and remain read only. The revision
selector accepts an existing audit revision; earlier revisions seen in the mounted editor
are linked separately. This is not a complete server-side revision listing. The complete
candidate and every base release are retained when editing an existing composed proposal;
the new-proposal form currently starts from a single supplied baseline. Activation and application history are described below; real governance/native acceptance
is T079.

`/models` lists published installed-model records separately from supplied catalog
availability. Model detail shows the actual installed version, source/model revisions,
actor, timestamp and required capabilities. Its source-bundle export verifies the model
record again after reading the bundle; a concurrent change blocks the download. Model
application history is paged, optionally scoped to a model, and retains exact preview,
operation, source and review observations from the time of activation.

`/model-previews/new` selects an exact supplied release or an approved proposal candidate.
Unapproved proposals and blocked/withdrawn catalog entries cannot be selected. A fresh
capabilities read supplies the opaque native model revision; the UI requires current
OpenMIS write ownership and an available administrator revision. Preview creation is a
durable control operation and performs no activation. `/model-previews/{id}` displays
source identity, bundle/preview/native revisions, expiry, all changes and blockers through
search and 25-row pages. Record counts remain exact decimal strings; counts per definition
may overlap and are not summed into a misleading total.

A published process keeps its approved, pinned metadata model if the provider later
withdraws that release. Its guided forms remain usable for new submissions, subject
to current permissions, required fields and native compatibility. Changing the model
still requires the applicable provider's approval.

Activation submits the exact preview ETag, native revision, bundle revision and a retained
idempotency key. Expiry, blockers, blocking changes, stale native observations, read-only
state and pending operations disable the control. Client time is advisory; the server
rechecks source authority, permissions, native state and expiry inside the activation
protocol. An accepted or pending receipt is not an installed model. Only a completed
application result matching the preview, source, bundle and operation is shown as completed.
Failed, pruned or mismatched results cannot report success. The page links the recorded
operation for recovery/cancellation, and application history shows retained evidence as
historical observations rather than assertions about current reviewer decisions.

The compatibility page lists only locally registered assessment profiles from the
capabilities response. Profile availability is not certification. Reports display actual
findings, remediation and certified capabilities; missing, incomplete and incompatible
reports cannot enable the transfer form. A compatible report still requires an enrolled
generation and fresh local verification before ownership can change.

Handover pages show the recorded transition, blockers and independently verified checks.
Operator notes do not mark checks complete. Requests to advance or abort are data-only
management operations; they never run host commands. A completed management receipt links
to the handover and explicitly distinguishes recording a request from activating a writer.
The page polls boundedly until activation or an error. Aborting does not reopen writes.

Every management submission retains its original random idempotency key, revision and
payload when a response is uncertain. Its form stays disabled until an explicit retry of
that same request resolves, or the user checks Operations. Known rejections retain editable
form text and ask for a refresh. This in-memory retry state lasts for the mounted page;
after closing the page, inspect Operations before submitting a replacement request.

The server loads the configured asset package once through an anchored directory descriptor,
rejects symlinks/non-files and enforces 64 MiB per file and 80 MiB per package limits.
Only its five named files are served. Runtime bootstrap is separate and non-cacheable.
Assets have digest ETags and revalidation; HTML has no-store. Content Security Policy,
frame restrictions, nosniff, same-origin resource policy and a no-referrer policy accompany
the package. No resource path depends on the source checkout or launch directory.

Build tools require a checkout; installed applications do not. From the workspace:

```bash
source dev/environment.sh
make wasm-bindgen
python3 tools/build_ui.py --output "$PWD/artifacts/ui/package" \
  --wasm-bindgen "$PWD/.cache/wasm-tools/bin/wasm-bindgen"
```

Select a new absolute output directory. Set `resources.static_assets_root` to that package
in the server configuration; the path follows the usual file-relative rules. Set the API
base and callback path there as needed; rebuilding the UI is unnecessary. The browser
uses the page's origin, and the configured OIDC redirect must match its callback URL.
HTTPS is required except explicitly enabled loopback development. See the
[configuration contract](../specs/001-openmis-foundation/contracts/configuration.md).

`make check` runs `make build-ui` to stage the shared frontend in `dist/desktop`
before checking the desktop crate. It tests the embedded assets, native transport,
state and asset relocation. Run WASM-target Clippy separately to check browser code.

```bash
cargo clippy --locked -p openmis-ui --target wasm32-unknown-unknown --all-features -- -D warnings
```

Browser tests need the pinned Playwright dependency, its installed Chromium build, and the
explicit `PLAYWRIGHT_BROWSERS_PATH`, `OPENMIS_UI_BUNDLE`, `OPENMIS_UI_EVIDENCE_ROOT` and
`OPENMIS_FIXTURE_MANIFEST` settings. Run
`uv run --frozen pytest -q tests/ui/test_browser.py tests/ui/test_management_browser.py tests/ui/test_catalog_browser.py tests/ui/test_process_browser.py tests/ui/test_proposal_browser.py tests/ui/test_model_browser.py`.
The catalog suite also requires the absolute `OPENMIS_BAM_PREPARED_BUNDLE` path. Its digest
must match the independently recorded pinned artifact; the test inspects every definition
category, paging and final source entries without native activation or an upstream request.
The native manifest is the repository's integration prerequisite; these browser cases use
controlled API fixtures and do not claim native database or provider compatibility. They
exercise the actual packaged WASM under the server's CSP. Real provider/HTTP tests are
separate, and T032 must combine the foundation acceptance evidence.

The current local browser setup uses Playwright 1.66.1 / Chromium 161.0.8219.4. One missing
ALSA runtime library was downloaded with APT verification and extracted under the local
browser sysroot; no system package scripts were run. Set its library path only for the
browser test process. Version/digest evidence is recorded with T031 acceptance.


Research records are available under `/workspace`. It lists authorized records in
bounded pages and offers space/project creation when writes are available. Research
forms load their native type definitions, preserve exact values and retain inputs
through recoverable failures. Reference choices browse authorized pages or look up
an exact record identifier; they do not depend on the later indexed-search service.
A lost submission response retains its exact request key, and accepted/recovering
operations remain pending until the server publishes a completed result.

After a definitive revision conflict, record and workspace saves are disabled until
“Reload and compare” reads the latest record and definitions. The comparison shows
current values beside retained inputs and requires an explicit choice for each edit.
“Continue with reviewed values” prepares a form; it does not save. The subsequent save
uses the newly observed revision and a new request key. Untouched fields keep the latest
server values. Another concurrent change can still reject that save safely.

Reloading rechecks reference and destination access and drops inputs for hidden,
noneditable, removed or incompatible fields. A temporary reload failure keeps inputs
only in memory, hidden until verification succeeds. Lost mutation replies stay locked
to the original intent and are resolved through exact retry or Operations. Access denied
while polling clears the editor without implying that the operation was rolled back.
Record-level access failures clear dependent detail/history views; expired sessions and
unmounted pages invalidate late responses. No editor draft is written to browser storage.

Controlled browser coverage for these routes is in
`tests/ui/test_record_forms_browser.py`; use the same explicit browser/package/
reference environment as the other UI suites. These tests are separate from the
native guided-process scenarios registered as `cargo test -p xtask --test record-forms`.
The latter require the T090 executor and `OPENMIS_FORMS_SETTINGS`. The measured
three-case US3 result is retained in `artifacts/acceptance/us3.json`; its scope is
the isolated native fixture and original synthetic supplied metadata.

Guided submissions can select an explicit published process, node and input/output
binding before loading a record form. The selected revision stays pinned while the
form is open. The browser combines native, approved-source and node requirements;
changing guidance reloads the form. Ordinary forms omit `process_context`.

The `process_submission_context/1` capability is enabled only through explicit
HTTP assembly with the matching native guidance service. The worker checks both
the published and current process workspaces, the resulting record placement,
source/native definition compatibility and the complete resulting property set.
Native access, workspace and definition locks remain held through preparation.
The control decision invalidates a changed process-head observation; decided
recovery uses the retained snapshot without contacting a source-review provider.

Control migration `0027_process_context.sql` retains staged intent separately from
successful submissions. Publication inserts immutable provenance atomically with
the completed receipt. Failed saves retain authorized field errors without
publishing a submission. No process metadata is added to native tables, property
values or history. Apply control migrations with the existing explicit migrator
before starting a runtime built against this version.

The `process-submissions` control fixture suite exercises real PostgreSQL prepare,
commit, rejection, publication and recovery using a separate controlled participant
database. It does not certify native openBIS compatibility. US3 native/browser
acceptance remains the `record-forms` scenario suite (T090).

Native form acceptance uses an isolated physical-copy fixture and its existing
single-writer handover controller. Build `xtask` and a fresh UI package, then use
`uv run --frozen python tools/forms_setup.py --governance-settings <absolute-private-settings>
--output <fresh-absolute-root> --ui <absolute-ui-package>` to derive a new candidate
adapter profile, private native bindings and the original CC0 forms catalog.
The setup does not qualify a production installation. Its source fixture includes
a generated identifier, exact integer score, process-required vocabulary, multiline
Unicode notes and a typed reference.

Set `OPENMIS_FORMS_SETTINGS` to the generated private `settings.json`, then run
`cargo test --locked -p xtask --test record-forms -- --test-threads=1`.
Every case uses the packaged WASM and real HTTP responses, settles native mutations,
compares complete preexisting native rows and history, and hands ownership back to
Java before independent V3 readback. The controlled transport can lose an accepted
response or hold an original read response; it does not manufacture API replies.
The committing observation window pauses an actual coordinator after participant
resolution, with publication still pending. Failed cases retain their evidence and
cannot produce a passing receipt.

Workspace and type pickers offer explicit filters for the current authorized page;
clearing the filter or paging does not invoke unsupported indexed-search parameters.
Types that request native identifier generation display that field read only.

After all three cases pass on the same frozen inputs, assemble their reports with
`uv run --frozen python tools/forms_acceptance.py --reports <create-report>
<recovery-report> <accessibility-report> --output <fresh-absolute-acceptance-path>`.
The assembler checks stable native build identities before and after each handover;
worker IDs and start times remain in the original case reports. Its source hash is
recorded separately from the measured scenario implementation. A passing US3
receipt does not qualify production deployment or the full compatibility profile.

Record search is available at `/records` when `search_entities` is advertised. It
uses the public typed search API for identifier/code/name, type, location and
metadata predicates, with stable sorting and opaque cursor paging. Property
comparisons load their public definitions and reuse the record form controls for
exact numbers, vocabulary choices, authorized references and ordered arrays.
Filters are applied explicitly; changing them disables paging until applied.

The current view is retained in a bounded URL, including filters, sort order,
page and selected record. Following a location, property reference or relationship
retains that view, an immediate previous-record link and a link to the original
selected record across longer chains. Returning to the results
restores the selected record. Oversized or invalid view addresses report an error;
links cannot silently drop context. These are in-view settings, not named saved
searches or access grants. Every request still requires current authorization.
Results identify accessible matches by kind, code, identifier, type and location;
no inaccessible-match totals are displayed.

Only an explicitly ready index permits an empty-result conclusion. Rebuilding,
unavailable and unreported readiness have separate messages. A stale cursor
prompts a first-page restart with filters retained. Exact identifier lookup remains
available independently of the search index. The controlled API browser suite is
`tests/ui/test_record_search_browser.py`; run it with the same explicit bundle,
browser and fixture settings described above. Native indexed-search correctness is
covered separately by the search integration suite; this UI suite does not certify
native compatibility or researcher usability qualification.

Record details now include immutable dataset inventories, mutable file and directory
browsing, available record history and named snapshot groups. Unavailable, archived,
external, container and unindexed datasets each explain their state; an empty file
list never substitutes for unavailable storage. File and snapshot inventories use
bounded public pages and opaque identifiers. Native file attribution is separate
from OpenMIS-only description/metadata attribution. Snapshot labels and group
attribution are also OpenMIS-only; captured entries retain exact native version
identities. No private storage locations are exposed by these controls.

Mutable-file actions include directory creation, annotation edits, rename, move,
copy, trash, restore and permanent deletion. Destination pickers browse accessible
objects/collections and their active directories. Current resource revisions and
request keys remain fixed during retries; conflicting edits are retained, and
pending or uncertain operations cannot be presented as complete. Permanent deletion
requires an explicit confirmation that content and retained versions are removed.
Snapshot creation uses the observed owner file-list revision. Removing a snapshot
group requires its revision and an explicit confirmation; it retires the OpenMIS
label while retaining the audit manifest and native file versions.

`tests/ui/test_files_browser.py` exercises these panels with the real shared WASM
package and controlled public responses. Native file/storage behavior remains the
separate T099/T104 evidence; full US4 native/browser qualification is T109. Browser
file selection, upload/replacement, streaming download and resumable transfer
controls are described below; panel availability messages do not claim a download succeeded.


File transfers are available at `/transfers`, with individual status and recovery at
`/transfers/{id}`. Start from **Attach files here**, **Register dataset files**, or
**Replace file content** on the owner record. Dataset registration reuses canonical
typed metadata fields and optional pinned process/node guidance; the server generates
the dataset identifier. Replacement retains the observed file revision and rejects a
changed destination rather than silently updating the precondition.

File and directory selection preserve Unicode relative paths and empty files. Empty
directories are not included. The upload engine reads at most one 8 MiB Blob slice at
a time, hashes incrementally, and lets Fetch supply Content-Length. It never calls
`File.arrayBuffer()` or builds a complete-file buffer. Manifest arithmetic rejects
sizes outside JavaScript's exact integer range. Accepted-chunk pages are checked
against server geometry and selected local bytes before resuming; retained chunk
ranges use bounded metadata, with safe idempotent resubmission as the fallback for
extremely fragmented progress. No writes occur while reading a progress cursor.

**Start or resume staging** and **Publish staged files** are separate actions. The
server may still report `created` or `uploading` before finalization verifies content;
locally computed complete checksums enable publication without claiming it has
already succeeded. Final results require committed state, complete progress, file
checksums and matching published identities. Publication polling follows the durable
operation even before the transfer itself enters `publishing`, and stops after 30
minutes or 900 checks. Cancellation requests can be too late; staged, pending,
recovering, cancelled, expired and published states remain distinct.

A session-storage journal retains exact creation/finalization/cancellation keys and
metadata, scoped by installation, API endpoint and identity. It contains no file bytes
or credentials, is limited to 4 MiB per transfer, and is retired after a confirmed
terminal outcome. Storage failure prevents starting a mutation without recovery
intent. Reload requires selecting the original files again. A transfer with no local
journal can be opened by identifier or through Operations; the server manifest and
accepted chunk digests remain authoritative. Pausing stops at the current bounded
request; closing the page does not cancel server work.

Dataset files, mutable files and snapshot entries expose downloads where supported.
Mutable and captured content uses the exact native version. Browsers with a writable
file picker stream bounded HTTP ranges into a user-selected file, check lengths,
Content-Range, ETag and SHA-256, and close only after complete verification. A paused or
interrupted download can resume in the same page. Cancellation or an integrity failure
aborts the temporary write, preserving an existing destination file. Reload starts a
new download. Other browsers can use their download manager; the UI explicitly leaves
completion and resume status to that manager and does not report verified success.

Transfer control responses use a 16 MiB/60-second budget, also used for operation
responses when transfer support is negotiated and a larger proposal budget is not
needed. Binary requests retain the same origin, session, CSRF, redirect, concurrency
and timeout boundary as JSON requests; each binary response is bounded to 8 MiB and
error bodies to 64 KiB. Unexpected full-file responses to ranges are rejected before
reading their body. The browser suite is `tests/ui/test_transfers_browser.py`. It uses
controlled public HTTP responses and real WASM/file APIs; 10 GiB native handover,
concurrent interaction and measured memory qualification remain T109.


Record history shows native validity intervals as recorded values over time, including
nullable authors and precise array values. It does not infer missing before/after events.
Paged refresh removes earlier content when access fails. Redacted relationships omit
related identities and annotations.

Record lifecycle controls explain native deletion batches, original-location restoration,
permanent empty-space/project deletion, and storage-dependent archive availability.
Explicit confirmation is required. Accepted requests remain pending until their durable
operation finishes; exact request retries use the original key and revision. Completed
archive requests display the returned availability even when the native action was a no-op.
Pruned or inconsistent results require inspection of Operations before further changes.
