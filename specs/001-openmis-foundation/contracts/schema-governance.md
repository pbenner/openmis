# Supplied Metadata Models, Processes, and Source Review

This contract uses [the normative terminology](../spec.md#terminology). OpenMIS supplies
metadata models; data stewards compose data models by defining workflows and metadata
bindings at every node. Source maintainers review additions and changes to reusable
metadata definitions. BAM masterdata maintainers are the authority for BAM-based changes.

## Responsibilities

| Actor | Responsibility |
| --- | --- |
| OpenMIS product/catalog pipeline | Prepare, verify, package, and ship available versioned metadata models and their source policies |
| Data steward | Compose workflow and node metadata into a data model; propose missing metadata definitions and follow their review |
| Source maintainers | Review and approve the exact additions/changes affecting their model |
| Local administrator | Control local access and compatible activation; cannot substitute for source approval |

The normal steward workflow starts from the supplied catalog. It never requires cloning
a repository, executing a Python exporter, writing Rust, or preparing model bundles.
Those preparation steps belong to the OpenMIS development/release pipeline.

## Supplied catalog

Each catalog entry binds a provider, source repository, model generation, immutable
revision, content digest, required capabilities, compatibility status and review policy.
Artifacts are shipped or delivered through the configured trusted catalog mechanism;
a new installation includes the supported BAM metadata model. Showing an external repository
link alone does not satisfy availability.

Catalog listing returns concise manifests; release details include the prepared definitions
so the editor can inspect and use a metadata model before installation. Approved proposals become
new immutable catalog entries with their review lineage, without rewriting older entries.

Published source releases can establish approved baseline content. Reusing an unchanged
baseline in a local process does not trigger a new upstream review. New or modified
definitions, including extensions derived from a governed model, require source approval.
The declarative bundle's metadata is never itself proof that approval exists.

An explicit provider withdrawal does not retroactively disable a published process
using its pinned approved release. Existing processes remain usable for new research
submissions and staged dataset finalization under current access and native constraints.
Retain the immutable catalog artifact and its original approval/provenance. This rule
does not relax current source approval checks for metadata additions or changes.

Existing model-preview/apply operations become internal-to-the-workflow activation tools:
they resolve a supplied catalog entry or a verified approved proposal. They no longer
accept an arbitrary bundle for direct activation. The metadata model/proposal and API contracts
enforce the same condition regardless of the client.

## Data model composition through process definitions

A process draft specifies name, purpose, workspace, pinned metadata model entries, and
workflow nodes. Each node defines instructions, responsible roles, typed inputs and outputs,
information to collect, and dependencies on earlier nodes. Dependencies form the workflow
graph; type/property references bind metadata to the nodes. An empty binding explicitly
indicates that no metadata is required at that node. References must resolve to the selected
approved metadata models. The process definition and those definitions form the data model.
An empty list of additional required properties never disables constraints of a selected
type. Only a node with no type or property bindings declares no metadata at all.

Selecting existing fields or requiring additional information for a particular process
means selecting existing metadata definitions for that node. Changing workflow structure
or such bindings changes the composed data model without changing its source metadata model,
and does not require upstream metadata review. Introducing a new property/type/term, changing a
datatype, weakening source constraints, or changing shared relationships does. The latter
creates a metadata model proposal; the editor cannot disguise it as process configuration.

Published process revisions are immutable. Updating steps creates a new draft and explicit
publication; catalog updates do not silently rebind existing processes. Drafts may reference
a pending proposal for preview, but publication and research data entry require approved
metadata model references. Preserve old published revisions for existing records and audit.

Process configuration lives in the OpenMIS control store. Research records remain native
openBIS entities and keep their original identifiers and history. Handback preserves those
records; openBIS need not implement the OpenMIS process-design interface. This feature
provides process definitions and guided forms, not an automation/execution engine.

## Proposals and review evidence

The model-aware editor produces a candidate declarative bundle and a human-readable diff;
the steward works with definitions and forms rather than implementing a model package.
Each proposal records base catalog entries, exact candidate content, rationale, affected
definitions, derived review authorities, and a revision. The server computes the canonical
candidate digest and derives authorities from source lineage, not proposer-supplied flags.

An exported review package includes the base revisions, candidate digest, full diff,
affected definitions, compatibility implications, and a source-compatible contribution
artifact. Export does not submit a pull request or send a message. The operator/steward
submits through the source repository's workflow; explicit later integration may automate
submission only when separately authorized.

Review verification receives references to review evidence, then checks them against the
configured source repository and its recognized maintainer identities or trusted publisher.
Record authority, reviewer identity, decision, evidence reference, reviewed revision/digest,
base revisions, verification time and verifier policy revision. A URL, comment, successful
technical check, local role or client-supplied approved=true is not sufficient evidence.

For BAM-based changes, BAM masterdata maintainers must approve. Every affected authority
must approve cross-model changes. A local namespace or renamed package does not remove
the parent model's authority. Author mapping comes from trusted catalog configuration,
not an editable property of the proposal.

An explicit maintainer approval can authorize an exact reviewed artifact even before
upstream merge; merging or publishing is mandatory only when the configured source policy
requires it. Artifact and review content must match. A merged change that differs from
the approved candidate requires fresh evidence for that actual content.

## State transitions and activation

draft -> in_review -> approved, changes_requested, or rejected.
Changing any candidate content or base revision creates a new proposal revision and
invalidates prior approval. Superseded revisions retain their audit history but cannot
authorize activation. A request to verify evidence updates state only from verified facts.

The candidate revision identifies content and bases; the resource revision/ETag also changes
on review-status updates. Approval binds the candidate revision, so recording review evidence
does not invalidate itself. Historical proposal resource revisions remain readable for audit.

An activation must satisfy all of these conditions at its commit boundary:

1. Candidate digest and base revisions still match the approved proposal.
2. Every derived source authority has verifiable approval covering that exact revision.
3. Review authority and any required freshness/revocation checks remain valid.
4. The live installation matches the reviewed compatibility preview.
5. Native constraints, dependencies and data-preservation checks pass.
6. The caller has local activation permission.

Failure of any condition blocks activation. Unavailable required verification is not
approval. Existing approved processes and metadata models remain usable during review or outages.
Do not retroactively rewrite old research records or destroy an active version because
a new proposal is rejected. Restrict pending proposals to drafts/preview; they are not
selectable in active data-entry workflows.

Maintain the durable mutation and idempotency rules from api-semantics.md. Governance
preconditions must be rechecked before the irreversible commit decision, alongside the
native model revision. Local administrator privileges cannot bypass the source gate.

## Acceptance cases

| Case | Expected outcome |
| --- | --- |
| G01 Supplied catalog | Steward can discover and use the supported BAM metadata model without preparing it |
| G02 Data model composition | Workflow nodes declare metadata bindings; existing definitions stay unchanged and composition needs no upstream review |
| G03 Missing field | Editor creates an inactive proposal and source-review package |
| G04 Local administrator approval | Does not satisfy BAM maintainer review |
| G05 Pending/rejected/requested changes | Activation denied in every UI and SDK/API |
| G06 Verified exact approval | Compatible approved proposal can activate with complete provenance |
| G07 Content/base edited after approval | Prior approval invalidated; fresh review required |
| G08 Forged/wrong-repository reviewer | Evidence rejected and proposal remains inactive |
| G09 Verification unavailable | New activation blocked; existing approved work continues |
| G10 Multiple source authorities | All affected owners must approve |
| G11 Renamed local extension | Inherited source-review obligations still enforced |
| G12 Catalog update | Existing published processes remain pinned |
| G13 Pending process dependency | Draft preview allowed; publication/data entry blocked |
| G14 Approved but incompatible change | Native integrity checks still block activation |

All scenarios run through browser, Linux desktop, Python and Rust clients. Review-provider
fixtures are controlled test evidence, not actual external submissions or approvals.
