# Metadata and data-model governance

A **metadata model** supplies reusable definitions: types, properties, vocabularies,
relationships and constraints. A **process definition** stores a research workflow
and its bindings to pinned metadata definitions. A **data model** is the composition
of that workflow with metadata at every node. This feature guides research work;
it does not execute workflow steps automatically.

## Inspect supplied definitions

Open the metadata catalog (`/schemata`) and select a supplied release. Inspect its
provider, source repository/revision, version, generation, maintainers and approval
basis. Search definitions and follow exact type/property/vocabulary references.
Complete definition inspection preserves details that do not fit in the summary.
Inspecting a release does not activate it in the native installation.

Supplied releases are prepared by the product/catalog pipeline. A steward does not
download or run bam-masterdata, prepare a package, repair source paths or upload a raw
bundle to begin composition. That pipeline independently inventories the pinned source,
reconciles export completeness, preserves rules/provenance and packages immutable
catalog artifacts. [Development notes](governance-development.md) describe that separate
technical responsibility. Preparation is not source approval or native compatibility.

## Compose and publish a data model

Open data models (`/processes`) and create a process definition in an authorized
workspace. Give it a name and purpose. Pin the exact approved metadata releases it
will use; refreshing the catalog does not upgrade a pin.

Add workflow nodes with instructions, responsibilities and predecessors. At **every
node**, bind the intended input/output types and required properties from the pinned
definitions. Inspect each binding, including types with similar codes. Add workflow
requirements without weakening source-required fields. Responsibilities do not assign
permissions. Remove a release's node bindings before unpinning it.

Save the draft and wait for its completed receipt. Review the saved graph, pins and
resolved definitions, then publish that exact draft revision. Pending proposals,
missing definitions, invalid dependencies or ambiguous bindings prevent publication.
Workflow-only edits use ordinary authorized revision control and do not require a
metadata maintainer's approval.

Publication retains an immutable process revision. Later edits create a new draft
while the previous published revision remains usable. Select an explicit historical
revision to inspect its workflow and bindings read-only. Provider updates do not
silently change published pins. A later source withdrawal does not erase historical
definitions or automatically rewrite existing approved work; changing definitions
still requires the applicable governance and compatibility checks.

## Propose a metadata change

Open metadata proposals (`/schema-proposals`) and select the supplied baseline.
Enter a rationale and use structured controls for supported type/property/assignment,
vocabulary/term or relationship changes. Inspect inherited constraints and the complete
candidate. Apply or discard an in-editor definition change before switching selections
or saving. Existing source definitions and provenance remain part of the candidate.
Unsupported structural/script changes have no automatic fallback.

Save the proposal and inspect the exact candidate and base identities. Draft proposal
definitions remain inactive and may be referenced for draft preview only; they cannot
be used to publish a process or bypass native activation rules.

Download the source-review package for the exact saved revision. It contains the
declarative contribution artifact, human-readable diff, candidate/base identity files
and instructions for every affected source authority. Export does not submit a pull
request, send a message or approve anything. A maintainer may need a corresponding
native source-code contribution; the export does not claim to generate that code.
Submit through the source project's normal process yourself or through an explicitly
authorized collaboration workflow.

## Verify source review

Provide the relevant source-review references and request verification. The server
uses the configured trusted authority/repository mapping, exact candidate digest,
reviewed head/bases, current maintainer permissions, decision, freshness/revocation
rules and any merge requirement. The proposal cannot choose its own approvers.
Every affected source authority must be satisfied; a local administrator cannot
replace their decision with a local approval button.

Candidate content or base changes require new review. Title/rationale edits preserve
candidate identity but still have their own resource revision. Historical receipt
success is evidence of that earlier check, not permanent activation permission.
Provider outages can block new verification/activation while existing approved work
and historical observations remain available. Synthetic fixture approvals are test
inputs and never establish real external maintainer approval.

## Preview and activate approved definitions

An authorized administrator opens model preview (`/model-previews/new`) and selects
an exact approved catalog release or approved proposal candidate. Preview compares it
with the current native model and reports changes, affected records, blockers, expiry
and precise source/native revisions. Review every blocker and impact; counts for
different definitions may overlap. Preview itself performs no native activation.

Activate only an unexpired, compatible preview with the exact displayed revisions.
The server rechecks current authority evidence, permissions and native state before
the irreversible decision. A stale preview, revoked approval, unknown validator,
missing dependency or incompatible existing record blocks the change. No raw-bundle
path bypasses the approved-source selection.

Wait for the completed application receipt. Acceptance or pending/recovering state
does not mean the model is installed. A lost reply keeps its original operation;
inspect or retry that intent rather than creating another activation. Reapplication
of equivalent definitions can be a no-op and must not invent native changes.

Installed models (`/models`) and application history show the actually published
version, source/model revisions, actor, time and retained review/application facts.
Export retrieves its recorded immutable bundle. History describes the decision at
that time, not the current state of an external review. Original native databases
and identifiers remain authoritative; governance does not authorize a schema conversion.

See [compatibility](compatibility.md) for the current candidate and incomplete release
gates, and [the researcher guide](user-guide.md) for using published process guidance.
