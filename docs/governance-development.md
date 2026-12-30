# Catalog and workflow development checks

The supplied catalog is a trusted product distribution input. It is not a candidate
upload endpoint. `server::catalog::install_supplied` takes an explicit absolute
artifact root, a typed manifest and a production/fixture mode. Production mode
rejects fixture manifests. Relative bundle paths stay anchored under that root;
source identity and exact file digests must match before the atomic import.

Control migrations 0019–0021 add immutable supplied release/authority snapshots and
workflow revision history. Run the existing explicit control initialization command
with the separate migration credential before starting a new runtime. Existing
native databases are never migration targets. Previously compiled runtimes retain
their historical migration set and must use their matching control fixture.

`ProcessServices` uses a current workspace authorization adapter, a bounded deadline
and concurrency limit. Create/update/publish use permanent idempotency receipts.
Published process revisions are immutable. References to proposed additions are
restricted to drafts through the authorized `ProposalPreviews` port; the default
reader rejects pending references. Composition preserves all source constraints.

Run `make check` with the documented local Rust/desktop environment. Domain workflow
checks are also available as `cargo test --locked -p xtask --test process-domain`.
The real PostgreSQL suites are `catalog` and `processes` in `tools/control_fixture.py`.
Prepare a fresh isolated control fixture using explicit reference configuration,
output, manifest, container name, mount, port and host-socket arguments. For a physical
copy fixture, also provide its current legacy role and private password-file binding.
Then run the tool's `test --manifest /absolute/control-manifest.json --suite catalog`
and `--suite processes` with the same `--reference-config`. Each suite installs its
own explicitly fixture-only catalog; neither depends on the other running first.
Do not use the historical T054 control fixture for new migration tests.

Receipts are in `artifacts/acceptance/t063`, `t064` and `t065`. These checks cover
catalog storage and process services. HTTP/browser governance, source-review verification
and native metadata activation have separate later acceptance tasks.

Proposal storage adds migration 0022. `ProposalServices` computes the candidate digest
and base-bound candidate revision, derives required authorities from trusted catalog
ownership and prior audit lineage, and retains immutable resource revisions. Draft
creation/editing never authorizes activation. The `proposals` PostgreSQL suite covers
identity, history, source lineage, permissions and persisted draft-preview lookup.
The `full_bam_proposal` Rust integration target additionally requires an explicit absolute
`OPENMIS_BAM_PREPARED_BUNDLE` and the isolated `OPENMIS_CONTROL_*_TEST_*` settings. It
checks the tracked preparation digest and every definition count, without native activation.
Source verification adds migration 0023 and appends immutable proposal revisions
through `ProposalServices::check_reviews`. Only candidate revisions and review URLs
are accepted from clients; reviewer identities, decisions, policy revisions and
timestamps come from the registered verifier. A permanent retry receipt is historical
evidence, not fresh activation permission. New checks during a provider outage record
unavailable evidence and cannot approve new activation. Existing catalog snapshots,
published processes and historical approvals remain intact.

`AuthorityRegistry::from_json` consumes explicit operator configuration containing
an `authorities` array of strict `ReviewAuthority` objects. Each policy specifies
its immutable source repository ID and URL, revision, API base, candidate manifest
and bundle paths relative to that repository, merge requirement, freshness window
(1–3600 seconds), request deadline (1–60 seconds), and fixture-only designation.
The immutable catalog binds each authority to its source repository; proposals
cannot supply or override these mappings. Production rejects fixture policies.
GitHub public sources require the explicitly configured `https://api.github.com/`
origin; GitHub Enterprise requires the source origin with `/api/v3/`. No default
endpoint, ambient proxy, credential discovery or absolute contribution path is used.
Application startup injects credentials separately, keyed by authority ID.

The GitHub adapter checks the configured numeric repository identity, current pull
head, human reviewer identity and current repository write/admin permission. It
rejects dismissed, superseded or unsubmitted reviews, rechecks head/review/permission
after fetching artifacts, and compares the exact candidate identity and canonical
bundle digest at the reviewed commit. Merged changes must also match the merge
commit artifacts. Review observations are bounded by policy freshness; activation
must make a fresh source check as well as validating the snapshot. One currently
authorized maintainer approval is required for every affected source authority.
This implementation uses the documented GitHub [reviews](https://docs.github.com/en/rest/pulls/reviews?apiVersion=2026-03-10),
[collaborator permissions](https://docs.github.com/en/rest/collaborators/collaborators?apiVersion=2026-03-10)
and [repository contents](https://docs.github.com/en/rest/repos/contents?apiVersion=2026-03-10)
protocols. It performs bounded read-only requests, never follows redirects or
download URLs, and never executes source content or submits a review.

The `review_authority` and `github_review` Rust targets use controlled fixtures;
the `proposals` PostgreSQL suite covers cross-authority approval, strict inputs,
history, stale revisions, outage behavior and idempotent review receipts. These
are not real external maintainer approvals. Activation and browser/native governance
acceptance have later tasks.

`ProposalServices::export_review_package` provides an authorized, read-only export.
It checks every immutable source artifact digest and the computed candidate/base
identity, then returns the complete declarative contribution artifact and exact
identity-file contents with source-relative paths from each authority's policy.
Submission instructions cover every inherited authority and the configured merge
requirement. Maintainers can prepare their repository's native code contribution
alongside these review artifacts; OpenMIS does not claim that a declarative bundle
is an automatically generated upstream Python patch. The export executes no source
code and performs no external submission.

The diff uses stable definition identities (including owner/property assignments and
vocabulary/term pairs), reports ordering changes separately, and retains exact old/new
values for changed fields. Removals are blocking review concerns. It makes no invented
existing-record counts or native-compatibility claims; those belong to activation
preview. The notation `release-id#/field/@identity/field` identifies a comparison
against that immutable source release; `@identity` replaces an unstable array index.
Large exports run outside interactive async workers and retain a bounded capacity
permit even if their requesting client times out. Source artifacts, output size,
definition counts and traversal depth all have explicit limits.

`ModelPreviewServices` accepts only the strict approved-source selector and an
expected native-model revision. It resolves immutable catalog content or freshly
rechecks every authority on an approved proposal. `RegisteredModelPolicy` binds
repository identities to explicit provider semantics and invokes the shared bundle
validator with operator-registered inventory, dependency and behavior evidence.
The request cannot choose that environment or bypass it. Native reference checks
also require each external definition to exist in the inspected database or the
proposed projection; the seven unresolved BAM institutional vocabularies remain
blockers when absent.

The native inspector requires a current instance administrator because impact
counts cross workspace boundaries. It uses a read-only repeatable-read transaction,
access/definition/record publication barriers, a statement deadline and bounded
metadata buffers. The revision fingerprints all pinned native definition tables.
Impact counts include trashed records, distinct owners of set-valued properties,
and vocabulary references in external dataset storage. Missing mandatory values,
changed value types/targets, new scalar uniqueness conflicts, protected metadata
and referenced removals block changes. New or changed scripts cannot be installed
through a preview; changing a behavior on existing records remains blocked until
its complete record-validation scan is verified. Unspecified source ordering and
flags preserve native values. Reapplying equivalent definitions is explicitly a
no-op; source annotations alone are not native SQL changes.

Migration 0024 stores immutable preview observations, projected targets, source
identity, managed activation scope, review facts and expiry alongside a durable
operation receipt. It adds an initially empty activation-scope table; preview
services cannot write that table. Only definitions in a previously published
activation scope can become removal candidates. Referenced removals are currently
conservative, including native history and references from other definitions that
may also be proposed for removal. A preview is an observation at creation time,
not an activation permit. Expired preview reads are rejected, while an authorized
retry returns its original immutable receipt. Activation rechecks the complete
source, native, scope and authorization state before committing.

Run the isolated `model-previews` control fixture suite for durable reports,
reconnects, retries, expiry and denial cases. The `model-native-preview` compatibility
target requires explicit absolute `OPENMIS_NATIVE_MODEL_OBSERVATIONS` and
`OPENMIS_BAM_READER_URL_FILE` paths. The `full_bam_native_preview` server target
requires `OPENMIS_BAM_PREPARED_BUNDLE` and that same private read-only URL file.
Native tests use controlled publication ports; they do not certify actual handover
or governance publication. T079 supplies those end-to-end proofs.

`ModelApplyServices` accepts the stored preview identity, its conditional revision
and the exact approved source/native revisions. It reruns the registered semantic
policy and source verification, then validates and writes through the existing
prepared-transaction coordinator. Native metadata, access and record locks protect
the measured impact assessment. The writer reserves identifiers only after a valid
plan, binds that plan to its transaction, and rechecks authorization and the native
fingerprint before preparation. Failed transactions may consume sequence values,
as PostgreSQL sequences are not transactional; they publish no successful change.

The writer implements the measured type/property/assignment/vocabulary/term slice.
It preserves omitted source ordering and flags, native defaults, attribution,
timestamp behavior and metadata deletion events. Existing assignment uniqueness
changes and official-term demotion are rejected because the reference API does not
support those transitions. New scripts and unknown native behavior remain blocked.
The independent Java API lifecycle observations are pinned in
`fixtures/manifests/openbis-7.0.0-metadata-lifecycle.json`.

Migration 0025 adds immutable activation intents, prepared results and application
history. Immediately before a commit decision, control checks the preview expiry,
source head, candidate/base lineage, managed scope and the deadline of freshly
verified review evidence. Invalidated evidence produces a durable abort. Once a
commit decision exists, recovery resolves the prepared native transaction and
publishes that exact result without asking an external review source again.
Definition, record and model readers remain behind publication barriers until the
catalog artifact, application history, managed scope and operation receipt are
published in one control transaction. A publication failure retains those barriers
and is recoverable without repeating native writes.

Reviewed releases retain their complete candidate, transitive source lineage,
authority-to-repository bindings and review provenance. Their identity is the
canonical content digest, so an extension can retain the source-declared version.
Reapplying identical reviewed content reuses the first immutable catalog origin;
it does not replace that origin with later review observations. Subsequent new
activation still requires fresh source verification. Supplied baseline releases
remain available offline. Their public routes require explicit service assembly;
they do not advertise a metadata compatibility profile.

The `model-native-writes` compatibility test requires explicit absolute
`OPENMIS_MODEL_WRITE_FIXTURE` and `OPENMIS_MODEL_NATIVE_LIFECYCLE` paths. The
`model_activation` server test uses the same fixture manifest and provisions
independent native/control database copies in its isolated fixture cluster. The
runtime writer is separate from the non-login schema owner. Test cases cover
rollback, retries, proposal edits after preparation, expired review facts, source
outages before/after a decision, atomic publication failures and no-op activation.
`tools/model_write_fixture.py` prepares this fixture from a read-only reference
dump, with all locations and endpoints supplied explicitly. It does not hand over
or alter the reference installation. Full Java handover and G01–G14 acceptance
remain T079; these transaction tests alone do not qualify production metadata
compatibility.

T071 provides the nine catalog/model routes in the public contract. Trusted assembly
attaches `ModelReadServices`, `PreviewApi` and, after registering its dispatcher,
the model activation queue through `ServiceState`. The ordinary executable remains
behind its configuration and compatibility gates. API replicas need only the native
reader; the worker owns mutation credentials and rechecks every activation gate.
Capabilities advertise only attached routes. For an instance administrator while
OpenMIS owns the installation, `get_capabilities.model_revision` supplies the current
native fingerprint needed for a first preview. A preview's ETag is its conditional
activation revision; its body also binds the exact source and native revisions.

Catalog lists return small summaries with source authority, approval basis,
required capabilities and published activation status. Details include the complete
prepared bundle. Migration 0026 stores derived capability/model-ID projections, so
listing does not repeatedly parse large artifacts. Model exports return the immutable
bundle from the latest published application; application history retains every
successful application. An installed model's native revision describes that application,
not an unverified claim about later external native changes.

Readers recheck native definition access and control publication revisions. Ordinary
authorized readers can inspect supplied/reviewed definitions offline; previews,
activation and their operation receipts require current instance-administrator rights.
Source outages return a retryable dependency error when fresh verification is required.
Catalog/model cursors bind the principal, route, filters, page size and publication
revision; changed views require pagination to restart. History is ordered by decision
time and application ID. Reads enforce response size, deadline and concurrency budgets;
large artifact parsing/encoding runs on bounded blocking workers. Production mode
excludes fixture-only releases.

The `model_http` and `model_reads` server targets use
`OPENMIS_MODEL_WRITE_FIXTURE`. They cover authenticated HTTP requests, real queue
dispatch, strict payloads, conditional requests, current receipt permissions, source
outages, offline reviewed browsing, paging and publication visibility. The
`full_bam_catalog` target additionally requires `OPENMIS_BAM_PREPARED_BUNDLE`; it
compares the entire returned BAM bundle against the pinned prepared artifact and
checks that browsing creates no native activation.

T072 adds the six process routes through `ServiceState::attach_processes`, using
an injected `ProcessApi` backed by `ProcessServices` and `NativeProcessAccess`.
For pending draft previews, inject the authorized `Arc<ProposalServices<_>>` reader.
Process creation, editing and publication write control data and permanent receipts;
they do not activate metadata or execute research workflows. Resource ETags bind
PATCH and publish requests; publication also checks the body's expected draft revision.
Cookie mutations use the shared origin/CSRF checks. All mutation bodies are strict
contract DTOs, with route limits of 4 MiB for drafts and 16 KiB for publication,
subject to the configured HTTP request limit.

Canonical workspace scopes use native technical IDs for authorization while the public
API keeps space codes and project permanent IDs. Reads of historical revisions and
retained operation results require access to both the current and historical workspaces.
Moving a process or revoking permissions therefore affects old receipts as well as
current records. A shared control revision snapshot covers access, workspace placement,
process changes and ownership epoch. Writes validate that snapshot under the installation
lock before changing control data, so a change after the final permission check aborts
without creating a process revision or receipt.

Process pages order by immutable process ID. Cursors bind principal, route, limit and
publication revision; process edits invalidate outstanding cursors. The reader scans
small workspace/head projections in batches of 64, authorizes before loading workflow
documents, and returns a continuation only when another visible item exists. Each call
has a 1,024-candidate scan limit and an 8 MiB response limit in addition to the service's
configured deadline/concurrency limits. Exhaustion returns a retryable capacity error.
Workspace checks are reused only within the same page and publication snapshot; visible
workspaces are rechecked before returning results.

The `process_http` integration target uses `OPENMIS_MODEL_WRITE_FIXTURE` to create
independent native/control database copies. It checks real space/project grants, sessions,
CSRF, lifecycle/history, strict input, conditional mutations, retries, proposal publication
blocking, cursor isolation, hidden-workspace pagination, access changes before commit and
unchanged native metadata. It is included in `make test-integration`. The original durable
process suite remains available through the control fixture runner's `processes` suite.

T073 adds the six proposal routes through `ServiceState::attach_proposals` and
`ProposalHttpServices`. Assembly injects a `ProposalServices`, its trusted source
`Verifier`, and an encoding concurrency limit of 1–4. The verifier's registry also
supplies the offline review-package instructions; clients cannot choose a different
review authority. All authorized definition readers can inspect proposals. Only the
proposer with a native writer role, or an instance administrator, can edit or request
a new source check. Local roles never constitute source approval.

`GET /api/v1/schema-proposals/{id}?revision=...` returns an immutable audit revision.
The resource ETag controls edits/checks, while `candidate_revision` identifies exact
candidate content and bases. Title/rationale edits preserve that candidate identity;
content/base changes invalidate its evidence. Review-check inputs contain only the
candidate revision and evidence references. Stored evidence comes from the registered
source integration, including explicit unavailable observations during outages. Retrying
an old check returns its historical receipt; activation still checks the current candidate,
authority lineage and fresh source facts. Review-package downloads contain the complete
candidate, diff and source submission instructions, and send nothing externally.

Proposal pages sort by immutable proposal ID and bind cursors to principal, limit,
epoch, access and proposal publication revisions. Unlike catalog summaries, the public
proposal-page contract includes complete candidate bundles. Page/detail limits are
72 MiB; review packages, which include both the proposal and contribution artifact, are
limited to 192 MiB. Draft inputs are bounded by 72 MiB and review-check inputs by 512 KiB,
subject to the configured HTTP request limit. Requests exceeding these limits fail
explicitly. JSON transport decoding and receipt encoding use at most four blocking
workers per HTTP state; proposal response encoding retains its own configured permit
until work finishes, including after a timeout.

When proposal services are attached, operation pages allow 76 MiB, and individual
proposal receipts use that response bound with a separate 192 MiB control-row inspection
bound for their retained request/result. Other individual operation kinds retain the
8 MiB bound. Storage checks logical row size before fetching its contents. Session,
provider binding, current native grants and receipt-owner/administrator scope are
rechecked after encoding. Boolean receipt authorization permits only its own access
barrier; canonical result policies still enforce publication and foreign barriers.

Proposal writes check access/publication evidence under the installation lock before
persisting history and receipts. Proposal editing remains possible while an older
candidate's activation is prepared; the activation coordinator detects that edit and
aborts before commit. No migration beyond 0026 is required.

Run `proposal_http` with `OPENMIS_MODEL_WRITE_FIXTURE` for source-review, revision,
paging, author permissions, access-revocation and commit-race cases. The
`full_bam_proposal_http` target additionally requires `OPENMIS_BAM_PREPARED_BUNDLE`;
it creates, polls, lists, reads and exports the entire pinned artifact through HTTP.
These targets are included in `make test-integration`. The original control-fixture
`proposals` suite and the prepared-activation edit regression remain required checks.

## Data-model editor

The shared browser UI provides supplied metadata-model discovery at `/schemata` and
process composition at `/processes`. The editor pins exact catalog releases, shows every
node's metadata references, preserves source-required fields and separates draft saves
from publication. Historical revisions are read-only. Source-review proposal editing and
activation screens remain the next tasks; no local approval is inferred from process
editing. See [the shared UI guide](ui.md) for limits, recovery behavior and browser tests.


## Metadata extension editor

T076 exposes inactive candidate editing and source-review observations through the public
proposal API. `proposed-declarative-source` is an additive bundle inventory method for
edited candidates. It records structural inventory, never independent evidence. Existing
baseline provenance remains intact; newly introduced symbols map to the exported declarative
review artifact. Supplied catalog ingestion rejects this method; a reviewed immutable release
may retain the exact approved candidate. `BundleEnvironment::verifies_inventory` and source
review verification remain independent activation gates.

The shared receipt controller in `ui::components::receipt` handles process and proposal
mutation retries, conditional revisions, polling and terminal outcomes. Candidate identities
and audit identities remain distinct in both the editor and review controls. Browser tests
exercise complete BAM artifacts, exact package downloads, failed/uncertain operations,
source decision states and read-only revisions. The cross-boundary `editor-candidates` test
uses explicit controlled evidence ports; it does not certify source authority or native
compatibility. Run its full pinned-BAM case with the absolute artifact path:

```bash
OPENMIS_BAM_PREPARED_BUNDLE="/absolute/path/to/bundle.json" \
  cargo test --locked -p xtask --test editor-candidates -- --include-ignored
```

## Model status and activation presentation

T077 uses the existing model/catalog/preview/application API. A preview binds a source
selector and candidate revision to a fresh native revision. The UI displays server-owned
changes and blockers, then submits an explicit activation request with the exact immutable
preview identity. Native ownership, expiry, source authority and record impacts remain
server/coordinator checks. Only a matching completed application receipt can populate the
completion screen. The installed model view and application history are separate reads;
no browser action promotes pending source definitions into the catalog or native database.

The shared page-read controller invalidates superseded responses and former sessions.
History reads use the model service's 64 MiB bound; ordinary preview/operation responses keep
their existing operation bounds. Controlled browser fixtures exercise pending/failed/stale/
expired/blocked paths and proposal-source selection. These tests are presentation and
transport evidence, not native activation qualification; T079 combines real governance and
native acceptance.

## Packaged catalog and clean startup (T078)

The product distribution contains the complete pinned BAM v0.20.0/v0 bundle,
original notices, attribution and exact preparation inputs. The build plan in
`dev/catalog/package.json` pins every file. `dev/catalog/manifest.json` binds BAM's
package, version, Git commit, content digest and maintainer authority. These are
trusted distribution inputs, not an upload or local-approval interface.

Reproduce the prepared bytes with `references/bam/preparation-metadata.json` and
`references/bam/behavior-source-bindings.json` using the pinned exporter procedure
in `references/bam/README.md`. The recorded preparation timestamp is part of this
immutable artifact; changing it creates a different bundle requiring a reviewed
pin update. Stewards use the distributed artifact and do not run the exporter.

From the build checkout, with absolute input/output variables and a fresh output:

```bash
cargo run --locked -p xtask -- catalog build \
  --input "bam-bundle=$BAM_PREPARED_BUNDLE" --output "$CATALOG_OUTPUT"
cargo run --locked -p xtask -- catalog verify --directory "$CATALOG_OUTPUT"
```

The build checks all pinned hashes, strict bundle contracts and source identities
before creating output. It does not fetch dependencies or contact a source
repository. Existing output is preserved. The root manifest is written last;
an interrupted build is unsuccessful and its incomplete output must not be used.
All packaged paths are relative, and the complete directory can be moved without
rewriting any bundle bytes. Give the runtime account read access to the completed
package; treat it as trusted, immutable installation content.

Set `resources.catalog_root` in the selected server TOML to the installed catalog
directory. Relative values resolve against that TOML file, and the documented
`OPENMIS_RESOURCES_CATALOG_ROOT`/`--set resources.catalog_root=...` overrides follow
the same configuration rules. There is no current-directory or source-checkout
fallback. Catalog resources cannot overlap native content or application-owned
mutable storage directories.

On `serve`, the server validates the bounded manifest and every anchored regular
bundle file before opening services. Digest, provenance, unsafe path, symlink,
contract or fixture-mode failures stop startup. The entire catalog is registered
atomically in the already initialized control database; an identical restart is
idempotent. No native metadata is activated. Authenticated catalog APIs are wired
into ordinary server startup, so the browser's supplied-schema pages work without
first running an activation. Previously installed immutable catalog entries remain
available when adding a new distribution. Database migration/installation
registration remain explicit operator steps.

The independent quality provider is packaged under `examples/quality` with its
source JSON and archive. It is explicitly synthetic CC0 fixture material, has a
separate fixture-only manifest, and cannot be loaded by production startup. Its
own directory can be checked with `catalog verify --directory ... --fixture`.
Production catalog reads also hide fixture-only releases in a control store.

Availability for browsing does not establish native compatibility or permission
to activate. BAM's seven absent institutional vocabularies remain unresolved
references, and extensions still require the affected source maintainers' review.

## Physical governance acceptance (T079)

The `metadata-models` and `steward-process-ui` xtask test targets execute real HTTP
services, the packaged WASM UI and the patched native 7.0.0 reference. They require a
private, absolute `OPENMIS_GOVERNANCE_SETTINGS` file with format
`openmis.governance-scenarios/1` and `fixture_only: true`. Missing prerequisites fail;
they are never passing skips. Run both targets with `--test-threads=1`: each scenario
retires the current Java generation, uses a new isolated native writer, and returns
ownership to a fresh Java generation. The evidence root also has an exclusive lock.

The settings contain explicit absolute paths for `executable` (built xtask),
`python` (the project venv interpreter), `native_bindings` (the existing native cycle
scenario configuration), `profile`, `inspection`, `catalog_queries`, `patch_manifest`,
`catalogs` (the production distribution and the independent fixture catalog), `ui`
(the packaged browser assets), `browser_cache`, `browser_libraries`, and
`evidence_root`. `browser_origin` is an explicit controlled HTTPS origin. The cycle
bindings select a dedicated physical native copy and a separate control PostgreSQL
fixture; never point them at an operational installation. Their selected adapter
revision must match the executable. Paths containing spaces and non-ASCII characters
are supported. These settings are test bindings, not product deployment defaults.

`authorities` is an array of `{policy, maintainers}` objects. Each `policy` has the
strict `ReviewAuthority` fields documented above, with the exact catalog authority
ID, repository and policy revision, a synthetic numeric repository ID, and
`fixture_only: true`. `maintainers` contains explicitly synthetic identities.
`repositories` maps those repository URLs to registered source semantics (`bam_v0`
or `native_declarations`). No authority or reviewer is accepted from a proposal.
The controlled source adapter consumes independently provisioned fixture observations
in a separate `governance_reviews_<epoch>` database; runtime credentials have only
SELECT on those observations. No source fixture tables are added to the control
schema, and no requests or reviews are sent to upstream repositories.

```sh
source dev/environment.sh
source dev/desktop-environment.sh
export OPENMIS_GOVERNANCE_SETTINGS=/absolute/private/governance-settings.json
cargo build --locked -p xtask
cargo test --locked -p xtask --test metadata-models --test steward-process-ui -- --test-threads=1
target/debug/xtask scenario supplied-schema-catalog --bundle /absolute/prepared/bundle.json
```

Individual public scenarios are `process-composition`, `schema-proposal-review`,
`schema-review-bypass-and-revision-change`, `approved-schema-update-and-conflicts`,
and `second-schema-provider`. For the two-case bypass scenario, select
`OPENMIS_SCENARIO_CASE=approval-bypass` or `candidate-and-resource-revisions`.
For `xtask test-ui --client browser --suite processes`, select
`steward-catalog-and-composition` or `steward-proposal-and-review`. The registered
Rust tests select these cases automatically and launch from unrelated working
directories. Each successful run retains its own `case.json`, actual native/controller
receipts, source and executable hashes, HTTP status observations and browser captures.
Credentials and sessions remain in private configuration files, outside the reports.

Crash cases interrupt the actual prepared-transaction coordinator. After a durable
commit, resumption completes that decision despite source unavailability. Before a
commit decision, the production fencing controller retires the actual mutation
container and storage probe, disables the old SQL roles, and transfers restricted
recovery ownership before aborting the undecided operation. The stale storage
descriptor must remain unable to write. An unresolved operation prevents ordinary
fixture handback; retain its generation and receipts for explicit fenced recovery.
Do not enable a new writer or remove prepared transactions manually.

The browser transport forwards actual responses from the running HTTP server under
the configured HTTPS origin. It uses issued test sessions and no fabricated API
responses; authentication protocol qualification remains a separate suite. Network
retry testing loses a response after the server processes a real request. Approval
fixtures prove governance behavior, not actual maintainer consent. Full BAM activation
still requires its missing institutional vocabulary dependencies. Guided record-entry,
desktop and SDK parity are qualified by their later tasks; T079 covers the implemented
catalog, composition, proposal, review and native activation interfaces.

Preservation reports compare complete research-row digests, native history, schema,
committed files and durable DSS service configuration. Native login/event rows and
DSS registration rows have separate retained digests: Java startup legitimately
renews session credentials and registration IDs. The independent service reader
compares their stable configuration without exposing credentials. Files belonging
to the explicitly named stale-descriptor probes are inventoried separately from
committed dataset files.


Guided record submission journals can be checked with the `process-submissions`
control fixture suite. Prepare a fresh control fixture, then run:

```sh
uv run --frozen python tools/control_fixture.py \
  --reference-config /absolute/path/to/fixture.json test \
  --manifest /absolute/path/to/control-manifest.json \
  --suite process-submissions
```

This suite provisions its own temporary participant database in the control-test
PostgreSQL cluster. It never uses openBIS tables as its controlled participant.
It checks atomic provenance publication, idempotency, invalidated process heads
and decided recovery after later workflow edits. The native/browser US3 suite is
separate and must pass before claiming guided-workflow acceptance.
