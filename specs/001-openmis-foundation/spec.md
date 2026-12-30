# Feature Specification: OpenMIS Foundation

**Feature Branch**: Not created; no branch hook is configured.

**Feature Directory**: specs/001-openmis-foundation

**Created**: 2026-12-27

**Status**: Draft — implementation in progress; setup tasks underway

**Planning amendment**: 2026-12-27 — the user added a web frontend, confirmed a Linux
desktop application, requested complete Python and Rust APIs, and emphasized speed and
scalability. These requirements extend the same feature.

**Metadata model governance correction**: OpenMIS supplies available metadata models.
Data stewards compose data models by defining workflows and binding metadata to their
nodes. Changes to supplied metadata definitions require review and approval by their
source maintainers, including BAM masterdata developers.

**Input**: User description: "OpenMIS is an openBIS derivative written in Rust. It has full database compatibility, but allows to integrate data models such as the bam-masterdata (github.com/bamresearch/bam-masterdata) and has a very userfriendly UI"

**Confirmed scope**: Target openBIS 7.0.0 with the user-approved local null-array history
patch for the initial implementation. Version 7.1.0 and other 7.x releases are deferred. OpenMIS and openBIS take
turns using the same unchanged database, with one application permitted to write at a time.

**Required implementation reference**: OpenMIS development, native behavior comparisons
and acceptance runs MUST use `openbis-7.0.0-openmis-null-array-history-1`: the downloaded
`openbis-release-7.0.0+1782999440.tar.gz` plus the local history-reader patch. Its exact
inputs and patched server digest are pinned in
[sources.lock.json](../../references/openbis/sources.lock.json) and the
[patch manifest](../../fixtures/manifests/openbis-7.0.0-null-array-history.json).
Use [compatibility-profile.patched.json](../../fixtures/openbis-7.0.0/compatibility-profile.patched.json)
as the candidate profile and the bundled sources together with the
[patch source](../../references/openbis/patches/null-array-history/README.md) as implementation evidence.
Preserve the unpatched archive, instance and observations for provenance and regression
comparisons; they do not substitute for the patched development reference. A complete
Git checkout or Software Heritage snapshot remains supplementary. The native schema
is unchanged, and the patch does not itself certify OpenMIS compatibility.

**User-mandated implementation constraint**: OpenMIS is written in Rust. This requirement
is carried into planning; no additional implementation technologies are selected here.

**Engineering amendment**: 2026-12-28 — the user requires well-structured, maintainable
code without hard-coded deployment paths. OpenBIS supplies compatibility evidence;
OpenMIS defines its own module boundaries and portable configuration. NFR-001–NFR-004
and SC-017–SC-018 make this requirement explicit and testable.

**Approved-release continuity clarification**: 2026-12-29 — the user confirmed that
provider withdrawal of an approved metadata model release does not disable existing
published processes pinned to it. New submissions through those processes remain
permitted, subject to current access and native validation. Metadata definition
changes still require source-maintainer review and approval.

OpenMIS lets research teams continue using their existing research records while adopting
domain-specific metadata models and a clearer interface for everyday work. The initial product
covers researchers recording and finding data, data stewards defining processes, and
administrators maintaining access and compatibility.

## Terminology

These definitions are normative for OpenMIS requirements, product text, and API
descriptions. They establish the user's intended meaning of data model in this project.

| Term | Meaning in OpenMIS |
| --- | --- |
| **Data model** | The complete definition of a research process: its workflow graph, the metadata associated with every node, and the rules linking them. It combines a workflow with definitions drawn from one or more metadata models. |
| **Workflow** | The graph of research steps and their dependencies, including the movement of inputs and outputs and the responsibilities at each step. This is the process structure within a data model. |
| **Workflow node / process step** | One step in that graph. Its metadata bindings specify the relevant entity types, properties, and information to collect; they refer to reusable definitions. An explicitly empty binding is allowed when a step requires no metadata. |
| **Metadata model** | Reusable definitions of entity types, properties, relationships, controlled vocabularies, and associated validation or presentation rules. These supply the vocabulary and constraints for metadata at workflow nodes. |
| **Process definition** | The versioned OpenMIS specification of a workflow and its node-level metadata bindings. Together with its referenced metadata model revisions, it represents a data model. |
| **Metadata model package** | A versioned distribution of metadata definitions and supporting tools. `bam-masterdata` provides BAM's reusable metadata model for composition into research data models. |
| **Recorded metadata** | Actual values attached to research records during work, such as a selected instrument or measured temperature. Definitions and constraints belong to the model; recorded values are instances of it. |
| **Database schema** | Tables, columns, constraints, and other database structures covered by openBIS compatibility. |
| **JSON schema** | A technical contract describing the structure of serialized data, such as a metadata model bundle or API request. |

For example, a data model may describe **Sample preparation → Measurement → Analysis**,
with sample and preparation information at the first node, instrument and acquisition
information at the second, and method and result information at the third. The steps and
edges form the workflow; reusable field/type definitions form the metadata model; their
combination forms the data model. These are illustrative labels, not asserted BAM codes.

Use **data model** for the complete composition and **metadata model** for the reusable
definitions. Qualify “schema” as database schema or JSON schema in explanatory text.
Bare “model” is acceptable only when its meaning has already been established locally.
Preserve upstream titles and technical identifiers, with their meanings mapped in contracts.

Describing a workflow does not imply automated execution. Scheduling, executable branching,
scientific job execution, and automatic retries of research steps require a separate
execution contract and are outside this feature. API request retries and server background
jobs are operational mechanisms, not execution of the research workflow.

## User Scenarios & Testing *(mandatory)*

### User Story 1 - Continue Working with an Existing openBIS Database (Priority: P1)

As an administrator, I want to switch an existing openBIS 7.x installation to OpenMIS and
back, so my team can adopt OpenMIS without converting its database or losing information.

**Why this priority**: Compatibility is the adoption requirement; a convenient interface
cannot compensate for changed record meanings, broken permissions, or lost history.

**Independent Test**: Use a representative copy of an existing openBIS 7.x installation,
including its file stores and access rules. Perform a controlled handover to OpenMIS,
read and change records, then hand back to openBIS and compare the results. This test
does not require importing a new metadata model.

**Acceptance Scenarios**:

1. **Given** a supported installation with records, relationships, metadata model definitions,
   permissions, and history, **When** OpenMIS inspects it before handover, **Then** it
   reports compatibility and required operational steps without modifying stored data.
2. **Given** a compatible installation and a completed handover, **When** an authorized
   researcher opens existing records, **Then** identifiers, values, relationships, file
   references, and accessible history retain their original meaning.
3. **Given** OpenMIS has created, edited, and performed supported lifecycle operations on
   records, **When** the administrator hands the installation back to openBIS, **Then**
   openBIS can read and continue editing those records without database schema conversion or data
   repair. Repeating the handover after openBIS changes yields the same result in OpenMIS.
4. **Given** an unsupported version or an unhandled rule required to preserve data
   integrity, **When** compatibility is checked, **Then** the affected capability is
   identified and activation for writing is blocked without changing the installation.
5. **Given** an identity with restricted access, **When** it browses, searches, follows a
   direct record link, edits data, or downloads files through OpenMIS, **Then** its
   permitted and denied actions match the existing installation's rules.
6. **Given** one application is active for writing, **When** an operator requests a
   handover, **Then** the documented process establishes exclusive write ownership before
   the receiving application accepts changes; an unverified handover cannot be reported
   as complete.

---

### User Story 2 - Compose Research Data Models and Propose Reviewed Extensions (Priority: P1)

As a data steward, I want to compose a data model by defining a research workflow and
the metadata associated with each node, using metadata models supplied by OpenMIS such
as BAM masterdata, so my team can describe its research process with reusable definitions
and propose missing definitions for review by their maintainers.

**Why this priority**: OpenMIS must make existing domain metadata models usable without asking
stewards to implement, package, or manually install metadata models. Process design belongs
to the steward; review of changes to a shared metadata model belongs to its source maintainers.

**Independent Test**: Start with the OpenMIS-provided BAM metadata model catalog. Define a
workflow and bind metadata to every node using its existing types, fields, and relationships.
Publish the process definition and inspect the resulting data model. Propose a missing field;
verify that it stays inactive until BAM maintainers approve the exact proposed revision,
then make the approved addition available without changing existing records.

**Acceptance Scenarios**:

1. **Given** an OpenMIS installation, **When** a steward opens the metadata model catalog,
   **Then** available versioned metadata models, including the supported BAM definitions, are
   ready to inspect and use with their provenance and review authority visible.
2. **Given** an available approved metadata model, **When** the steward defines workflow
   nodes, dependencies, inputs, outputs, responsibilities, and information to collect,
   **Then** every node has explicit metadata bindings to existing definitions, or an
   explicitly empty binding, in the process definition. The resulting data model requires
   no metadata model code or source-definition changes, and no upstream review for composition.
3. **Given** a missing type, property, term, or relationship, **When** the steward proposes
   an extension using the editor, **Then** OpenMIS records the exact proposed changes,
   base revisions, rationale, and affected source authorities as an inactive proposal.
4. **Given** a proposal based on BAM masterdata, **When** it enters review, **Then** BAM
   masterdata maintainers must review it; local steward or administrator approval alone
   cannot make its definitions available for active processes or data entry.
5. **Given** pending review, requested changes, rejection, or unverifiable approval,
   **When** any client attempts to activate the proposal, **Then** activation is blocked
   and existing approved processes, metadata models, and records remain usable.
6. **Given** verified maintainer approval for an exact proposal and its base revisions,
   **When** the approved extension is selected, **Then** OpenMIS validates compatibility,
   previews affected definitions and records, and makes the approved definitions usable
   only if both governance and data-integrity checks pass.
7. **Given** an approved proposal, **When** its content or base revision changes,
   **Then** the old approval no longer authorizes activation and a new review is required.
8. **Given** a process using an older approved metadata model, **When** a new approved version
   becomes available, **Then** the existing process retains its pinned definitions until
   an explicit compatible process revision is published.
9. **Given** a proposal affecting multiple source models, **When** approval is checked,
   **Then** every affected authority must approve; renaming an extension as local cannot
   bypass the review authority of the model it extends.
10. **Given** process and metadata model changes, **When** an authorized user inspects their
    history, **Then** source revisions, proposal revisions, reviewers, decisions,
    evidence, and activation outcomes are traceable.
11. **Given** a published process pinned to an approved metadata model release,
    **When** its provider withdraws that release, **Then** the process remains usable
    for new submissions, including finalizing an already staged dataset registration.
    Its pinned definitions and historical records remain intact. Current permissions
    and native constraints still apply; additions or changes require maintainer approval.

---

### User Story 3 - Record Research Data through Guided Forms (Priority: P1)

As a researcher, I want to create and edit records using forms that reflect the data model
for my research process, including its metadata requirements, so I can enter correct
information without learning internal type codes.

**Why this priority**: Everyday data entry is the main opportunity to improve usability
and data quality.

**Independent Test**: Use a preconfigured data model fixture and a researcher account to create
a project, collection, and typed object, edit the object, and link it to an existing
record. No metadata model installation workflow is needed for this test.

**Acceptance Scenarios**:

1. **Given** permission to create records in a space, **When** the researcher chooses a
   destination and record type, **Then** the form presents descriptive labels, grouped
   fields, required markers, units, help text, and appropriate value choices from the
   applicable metadata definitions and process requirements.
2. **Given** required fields, typed values, controlled terms, and object references,
   **When** the researcher submits invalid or incomplete values, **Then** the form
   identifies each affected field and the correction needed while retaining entered data.
3. **Given** valid information, **When** the researcher saves, **Then** exactly one record
   is created with the correct location, identifier, relationships, and attribution, and
   the user can immediately open it again.
4. **Given** an existing record, **When** an authorized researcher changes a permitted
   field, **Then** the change is saved without altering unrelated fields or relationships.
5. **Given** a complex model, **When** the researcher uses the core entry flow with a
   keyboard or enlarged text, **Then** every required field and action remains reachable,
   labeled, and understandable without relying on color alone.

---

### User Story 4 - Find Records, Follow Relationships, and Access Files (Priority: P2)

As a researcher, I want to locate records by familiar descriptions or identifiers and
navigate their relationships and files, so I can understand and reuse existing work.

**Why this priority**: Retrieval makes the recorded information useful across experiments
and reduces reliance on colleagues who know the original organization.

**Independent Test**: Use a seeded installation containing records with similar names,
cross-linked objects, varied valid placements, and accessible and restricted datasets.
Exercise search, navigation, upload, and download without creating a new metadata model.

**Acceptance Scenarios**:

1. **Given** records in several spaces and projects, **When** the researcher searches by
   identifier, name, or a supported property and filters by location or type, **Then**
   results expose only authorized matches and retain the selected filters during paging.
2. **Given** a record with semantic references and parent/child relationships, **When**
   the researcher follows those links, **Then** the interface distinguishes their
   meanings and provides a route back to the original record and its context.
3. **Given** an accessible dataset, **When** the researcher inspects and downloads a
   file, **Then** the correct bytes and metadata are delivered; unavailable external or
   archived content is identified without pretending a download succeeded.
4. **Given** permission to add a dataset, **When** the researcher uploads files and
   metadata, **Then** progress and completion are visible, and the saved dataset is linked
   to its intended record and remains usable after handover to openBIS.
5. **Given** an interrupted transfer or a denied file request, **When** the user inspects
   the result, **Then** the interface reports the actual outcome and a recovery action;
   incomplete content is not presented as a successfully registered dataset.
6. **Given** mutable entity files with existing versions, **When** an authorized user
   moves, renames, replaces, trashes, or restores content, **Then** native file history,
   references and access rules are preserved in both applications after handover.
7. **Given** an entity with mutable files, **When** an authorized user creates and
   retrieves a snapshot, **Then** its preserved bytes remain stable across later changes
   and the snapshot remains interpretable after handover.

---

### User Story 5 - Collaborate without Losing Changes or Provenance (Priority: P2)

As a researcher or data steward, I want clear change history and safe handling of
conflicting edits, so I can trust shared records and recover from routine mistakes.

**Why this priority**: Shared research records require accountable updates and predictable
failure handling.

**Independent Test**: Use two OpenMIS sessions on a seeded record, with openBIS inactive.
Exercise concurrent edits, a failed save, and a permitted deletion/restoration workflow,
then inspect the resulting record and history.

**Acceptance Scenarios**:

1. **Given** two people opened the same revision, **When** the second saves after the
   first has changed it, **Then** the second receives a conflict with a path to reload
   and reconcile, and the first person's changes are not silently overwritten.
2. **Given** a record with prior changes, **When** an authorized user inspects its
   history, **Then** supported historical entries remain intact and new changes identify
   who changed what and when.
3. **Given** a recoverable save failure, **When** the user retries, **Then** entered
   values remain available within the authorized editing session, no false success is
   shown, and retries do not create duplicate records or history entries.
4. **Given** a permitted deletion or restoration operation, **When** it is completed,
   **Then** its effect on records and relationships follows the supported openBIS
   lifecycle and is reflected consistently after handover.
5. **Given** access has been revoked during editing, **When** the user attempts to save,
   **Then** the operation is denied without committing changes or exposing newly
   restricted data.

---

### User Story 6 - Work from a Linux Desktop Application (Priority: P2)

As a researcher, I want an installable Linux application connected to the same OpenMIS
service, so I can perform the browser workflows with desktop file selection and transfer
progress while retaining the same permissions and records.

**Why this priority**: The user explicitly requires a Linux desktop client in addition
to the browser interface.

**Independent Test**: Install the desktop package against a seeded server and complete
the create, search, edit, relationship, model-review, and file-transfer scenarios without
opening the browser application.

**Acceptance Scenarios**:

1. **Given** a supported Linux workstation, **When** a user installs and connects the
   client, **Then** the same authorized workflows and data are available as in the web UI.
2. **Given** a large transfer, **When** a user chooses local files, monitors progress,
   cancels, or reconnects after interruption, **Then** the interface remains responsive
   and reports the actual server-side operation outcome.
3. **Given** an expired session or incompatible server version, **When** the desktop
   client connects, **Then** it provides a clear recovery action and does not accept
   changes under an invalid session or unsupported contract.

---

### User Story 7 - Automate Every Supported Operation (Priority: P2)

As a researcher or administrator, I want complete Python and Rust client libraries,
so I can automate data, model, file, access-management, and administrative workflows
with the same authorization and validation as the interactive clients.

**Why this priority**: First-class programmatic access enables integration with research
pipelines and prevents capabilities being available only through the graphical UI.

**Independent Test**: Run the published operation catalog against the same seeded service
through each library and compare successful results and negative cases with the public
service contract.

**Acceptance Scenarios**:

1. **Given** either library, **When** a caller performs any supported public operation,
   **Then** a documented typed interface exists with matching authorization, validation,
   pagination, history, file-transfer, and error semantics.
2. **Given** invalid values, an expired identity, a stale edit, or a retry after connection
   loss, **When** either client submits the request, **Then** errors are distinguishable,
   precision is preserved, and retries do not duplicate successful effects.
3. **Given** multiple server instances and long-running imports or file transfers,
   **When** requests move between instances or one instance stops, **Then** operation
   status remains accessible and acknowledged changes are retained.
4. **Given** an authorized administrator, **When** an identity, group membership or
   access assignment is changed through either library or graphical client, **Then**
   effective access changes consistently across all clients and the change is attributed
   in the supported history without granting extra privileges.

### Edge Cases

- A database reports a 7.x revision that has not been verified: identify it as unsupported
  and block activation for writing rather than silently treating all 7.x revisions alike.
- An existing installation contains custom types, historical records, shared objects,
  or objects outside collections: preserve these arrangements; do not force them into
  a simplified hierarchy.
- Required inherited or generated behavior cannot be reproduced: identify it during
  compatibility checks and block affected writes; do not silently drop the constraint.
- Two model packages reuse a code with different meanings, or have unresolved dependency
  cycles: identify the conflict and leave the installed model unchanged.
- A model update removes a field or term still in use, or makes an existing empty field
  mandatory: show affected records and block routine activation until data is reconciled.
- A local administrator marks a proposal approved, a review covers an older revision,
  or a source authority cannot be verified: the proposal remains inactive. Existing
  approved metadata models and processes continue to work.
- A process composition silently introduces a new property or weakens a source constraint:
  treat it as a metadata model change proposal and require the affected source's review.
- Empty and missing values, numeric precision, dates, time zones, Unicode labels, and
  units must retain their meaning across edits and handovers.
- Referenced objects are missing, inaccessible, or of the wrong type: explain what can
  be corrected without leaking the existence or contents of restricted records.
- A dataset's metadata exists while its files are unavailable: distinguish metadata
  access from file availability and preserve existing references.
- An operation fails midway, a request is retried, a session expires, or an operator
  attempts an incomplete handover: preserve committed data, report the actual outcome,
  and prevent partial success from being mistaken for completion.
- Empty workspaces, long lists, long labels, and forms with many properties must provide
  useful next actions and remain navigable with keyboard input and enlarged text.
- openBIS 7.x mutable entity files, snapshots, and trash coexist with immutable datasets:
  preserve both lifecycles and distinguish them in the interface and programmatic clients.
- Python, Rust, and browser clients encounter large integers, precise numeric values,
  stale sessions, interrupted streams, and newer contract capabilities: retain value
  meaning and report unsupported behavior instead of silently coercing it.
- Server or worker failure occurs between accepting an operation and recording its
  completion: recover its outcome before a retry can apply the change again.
- The application starts outside its checkout, from a different working directory, or
  with configured paths containing spaces or non-ASCII characters: resolve the same
  configured resources without source edits, recompilation, or machine-specific defaults.
- Configuration contains an unknown key, conflicting storage roots, an unavailable required
  directory, or a malformed endpoint: fail before admitting work, identify the setting,
  redact secrets, and leave existing research data unchanged.

## Requirements *(mandatory)*

### Functional Requirements

- **FR-001**: OpenMIS MUST support the new openBIS 7.x versions through a published
  compatibility matrix naming exact tested releases, required local patches, effective
  server artifact digests and database revisions. Planning
  MUST enumerate the initial 7.x targets; release claims MUST match verification evidence.
- **FR-002**: OpenMIS MUST use an existing supported openBIS database without structural
  conversion or required OpenMIS-specific database schema changes. Existing identities, codes,
  typed values, definitions, relationships, permissions, history, and lifecycle state
  MUST retain their meaning and remain intact.
- **FR-003**: Data created or changed by either application MUST remain readable and
  editable by the other after controlled handover. This includes model definitions,
  record changes, dataset registrations, and supported deletion/restoration operations.
  The initial reference is the patched build identified above. Native history comparisons
  MUST exercise null-containing string, integer, real and timestamp arrays, preserving
  their values and order rather than reproducing the unpatched reader's exception.
- **FR-004**: OpenMIS MUST provide a compatibility assessment before activating writes,
  identifying unsupported revisions, missing required data services, and unhandled
  validation or generated-value behavior. It MUST NOT report compatibility while
  silently bypassing rules necessary to preserve the supported installation's semantics.
- **FR-005**: The supported handover procedure MUST establish one active application
  writer at a time and verify that the outgoing application's writes have ceased before
  the incoming application accepts writes. Simultaneous application writers are outside
  this feature's support contract.
- **FR-006**: OpenMIS MUST map authenticated users to existing identities and enforce
  their effective roles, group memberships, and access scopes for all reads and changes,
  including search, direct links, relationship traversal, and file access.
- **FR-007**: OpenMIS MUST preserve existing dataset metadata and file references and
  provide authorized access to available content. Missing, external, or archived content
  MUST have an explicit availability state.
- **FR-008**: OpenMIS MUST supply a ready-to-use catalog of supported, versioned metadata models,
  including BAM masterdata, with source provenance and review authority. Packaging and
  technical integration are product responsibilities; stewards MUST NOT need to implement
  or prepare model packages to use the catalog.
- **FR-009**: Model integration MUST preserve stable codes and all applicable type,
  property, vocabulary, reference, inheritance, validation, generated-value, and
  presentation semantics in the pinned source model. Required unsupported semantics
  MUST be reported as blocking issues, never silently omitted.
- **FR-010**: Model previews MUST identify source revision, additions, equivalent
  definitions, updates, dependencies, and conflicts. Reapplying an unchanged revision
  MUST leave definitions and records unchanged.
- **FR-011**: Applying a model MUST activate the validated change set completely or
  leave the prior active model intact. Code conflicts, invalid definitions, and missing
  dependencies MUST prevent partial activation and produce actionable item-level errors.
- **FR-012**: Metadata model additions and changes MUST be reviewed and approved by the
  maintainers of every affected source model before activation. BAM-based changes MUST
  be approved by BAM masterdata maintainers. Technical validation or local administrative
  approval MUST NOT substitute for source review. Approval does not waive compatibility
  checks or permit discarding or invalidating existing records.
  Provider withdrawal of a previously approved release MUST NOT disable existing
  published processes pinned to it or their otherwise valid new submissions. It does
  not authorize unreviewed additions, changes or incompatible native definitions.
- **FR-013**: Metadata model and process history MUST record source/base revisions, proposal
  content revision, proposer, authoritative reviewers, decisions, evidence, and activation
  outcome. Extensions MUST retain their source lineage and review obligations.
- **FR-014**: Authorized users MUST be able to create and edit spaces, projects,
  collections/experiments, objects/samples, and dataset metadata as permitted by the
  supported model. Existing valid entity placements MUST remain supported.
- **FR-015**: Entry and detail views MUST reflect model-defined labels, descriptions,
  sections, required status, data types, units, value choices, reference targets, and
  generated or non-editable values. Internal identifiers MUST remain available for
  precise lookup without being the only explanation of a field.
- **FR-016**: Forms MUST identify invalid fields and corrective actions before accepting
  a change, retain input after recoverable errors, and clearly distinguish pending,
  successful, failed, and conflicted saves.
- **FR-017**: OpenMIS MUST preserve and expose semantic object references separately
  from parent/child provenance links and MUST validate new links against type, existence,
  and access rules.
- **FR-018**: Researchers MUST be able to search by identifier, name, and supported
  typed properties, filter by location and entity type, and browse stable, paged results.
  Each result MUST expose enough authorized context to distinguish similar records.
- **FR-019**: Record views MUST expose their location, related records, datasets, and
  available history, with navigation back to the originating context.
- **FR-020**: Authorized users MUST be able to register and retrieve dataset files with
  visible progress and final outcomes. Failed or repeated transfers MUST NOT create
  duplicate successful registrations or mark incomplete content as complete.
- **FR-021**: Core browse, search, entry, edit, model-review, and file-selection flows
  MUST work with keyboard input, visible focus, labeled controls, and text explanations
  of errors. At 200% zoom, required content and actions MUST remain accessible; color
  alone MUST NOT carry essential meaning.
- **FR-022**: Empty and loading states MUST explain what is happening and the available
  next action. Error messages MUST describe the failed user operation and a recovery
  path, without requiring the user to interpret internal codes.
- **FR-023**: Concurrent edits within OpenMIS MUST detect stale record state before a
  conflicting save is accepted and provide a reload/reconciliation path without silently
  overwriting another person's work.
- **FR-024**: Successful changes MUST preserve existing history and record actor, time,
  and changed information according to the supported openBIS semantics. Failed or denied
  operations MUST NOT appear as successful changes.
- **FR-025**: Supported deletion and restoration operations MUST enforce existing
  permissions, relationship constraints, and lifecycle semantics and remain interpretable
  by openBIS after handover.
- **FR-026**: The product MUST document supported releases, handover and recovery
  procedures, model preparation and update workflows, and ordinary researcher tasks.
  Compatibility gaps MUST be documented as gaps rather than represented as full support.

- **FR-027**: OpenMIS MUST provide a browser frontend and an installable Linux desktop
  application with parity for the core workflows, permissions, validation, and history.
- **FR-028**: Python and Rust client libraries MUST expose every supported public
  operation, including compatibility assessment and handover coordination, model
  administration, identity/group/access administration, data and relationship operations,
  history, search, and file transfers. Host-level deployment actions remain operator tasks.
- **FR-029**: Both libraries MUST provide typed requests, results and errors, documented
  authentication and version compatibility, paginated iteration, streamed file access,
  and operation-status handling. Programs MUST preserve identifier and numeric precision.
- **FR-030**: The service MUST support multiple OpenMIS instances sharing one installation
  without relying on process-local authoritative state. Instance loss MUST NOT lose
  acknowledged changes or permit duplicate effects from retried operations.
- **FR-031**: Long-running imports and transfers MUST expose durable status and bounded
  resource use without blocking unrelated interactive work; cancellation MUST distinguish
  stopping pending work from undoing a committed operation.
- **FR-032**: OpenMIS MUST preserve and expose openBIS 7.x mutable entity files, including
  supported rename, movement, deletion/restoration, snapshot, and history semantics,
  alongside immutable datasets. Compatibility claims MUST cover the required file services.
  Per-file descriptions and snapshot-group labels MUST be stored in the OpenMIS control
  database and remain OpenMIS-only (user decision, 2026-12-29). Clients MUST distinguish
  these annotations and their attribution from native file metadata and history. Native
  snapshot bytes and layout remain compatible; labels need not appear in openBIS.
- **FR-033**: Authorized administrators MUST be able to inspect and manage supported
  existing identities, groups, memberships, and access assignments through the graphical
  clients and both libraries, with the same effective-role rules and attribution.
- **FR-034**: Stewards MUST be able to compose data models by creating, revising, and
  publishing process definitions that describe workflow nodes and dependencies, inputs,
  outputs, responsibilities, and metadata bindings at every node. Bindings MUST use
  approved metadata definitions, with an explicit empty binding permitted where no metadata
  is required. Published processes MUST pin metadata model and process revisions;
  composition MUST NOT silently change the underlying metadata model definitions.
- **FR-035**: Stewards MUST be able to draft extensions to supplied metadata models through an editor,
  export a review package for the responsible source repository, and track review
  decisions. Draft, pending, changes-requested, rejected, and superseded proposals MUST
  remain inactive. External submission is an explicit action, not an automatic side effect.
- **FR-036**: Approval MUST be verified against the affected source authority and exact
  candidate content/base revisions. Changed proposals require renewed review. Missing,
  stale, or unverifiable evidence MUST block activation across all clients and direct API
  calls; neither a submitted review link nor a client-supplied approval flag is sufficient.
- **FR-037**: Catalog selection, process definitions, proposals, review status, and
  approved activation MUST be available through both graphical clients and the complete
  Python and Rust APIs, with identical server-enforced governance.

### Engineering and Maintainability Requirements

- **NFR-001**: OpenMIS MUST have cohesive modules with explicit responsibilities and
  dependency direction. Domain rules MUST be independent of external I/O and UI frameworks;
  service entry points MUST assemble dependencies explicitly. Compatibility-specific
  assumptions MUST stay in versioned adapters. Shared business rules MUST have one
  authoritative implementation, with no hidden global configuration or service lookup.
- **NFR-002**: Deployment-specific paths, service addresses, credentials and operational
  settings MUST be supplied through documented configuration or explicit caller input.
  Configuration MUST have one maintained definition per setting, typed validation,
  deterministic override precedence, and documented defaults and required values.
  Components MUST receive resolved settings instead of independently reading environment
  variables or inferring the installation from machine names or checkout locations.
- **NFR-003**: Server, worker, Linux desktop, SDKs and project tooling MUST support
  configurable resource locations and service endpoints without source edits or rebuilding.
  Packaged applications MUST run independently of the source checkout and launch directory.
  Relative paths MUST have an explicit resolution base; platform-specific locations MUST
  be resolved through documented platform facilities. Native storage roots MUST be supplied
  or verified from the installation. Required legacy relative layouts and named protocol
  constants may be fixed inside their owning adapters; portability MUST NOT alter native
  stored references or require an unrequested data migration.
- **NFR-004**: Invalid, missing or conflicting required configuration MUST prevent startup
  or operation admission before research data changes. Errors MUST identify the setting
  without disclosing secrets. Configuration and path behavior MUST have automated tests,
  including relocation, multiple independent configurations, and invalid inputs. Automated
  dependency checks and code review MUST enforce module boundaries and identify undeclared
  machine-specific assumptions; formatting or a path-string scan alone is insufficient.

### Key Entities *(include if feature involves data)*

- **Compatibility profile**: The exact openBIS release artifact and checksum, observed
  runtime and database revision, required installation capabilities, and evidence
  supporting an OpenMIS compatibility claim. Source provenance records verified facts
  separately from unverified upstream tag associations.
- **Space and project**: Organizational contexts with existing identity and access scope.
- **Collection/experiment**: A typed research grouping with properties and associated work.
- **Object/sample**: A typed research entity, such as a specimen, instrument, or person,
  with properties, placement, semantic references, and provenance relationships.
- **Dataset and file reference**: A data registration, its metadata, associated research
  record, content location, and availability state.
- **Metadata model package**: A versioned distribution of related definitions, dependencies,
  and supporting tools; BAM masterdata is the reference integration.
- **Metadata model catalog entry**: An OpenMIS-provided metadata model revision with a verified origin,
  compatibility status, and authoritative source maintainers.
- **Data model**: The composition of a process definition and its referenced metadata
  definitions, covering the workflow and metadata at every node.
- **Process definition**: A versioned workflow specification with inputs, outputs,
  responsibilities, and node-level bindings to pinned metadata model definitions.
- **Metadata model change proposal and review**: Exact proposed changes relative to pinned sources,
  their rationale, authoritative decisions, and revision-bound approval evidence.
- **Type and property assignment**: The definition of a record category and its fields,
  constraints, presentation information, inheritance, and value-generation rules.
- **Vocabulary and term**: A controlled set of allowed values with stable codes and labels.
- **Identity, group, and access assignment**: Existing actors and the scopes and actions
  they are permitted to use.
- **History entry and model application**: Attributed records of data changes and model
  installation outcomes, preserving the existing installation's audit meaning.
- **Entity file and snapshot**: Mutable content associated with a research entity,
  including its history, trash state, and preserved snapshots in the 7.x file model.
- **Durable operation**: An accepted change or transfer with a stable identity, owner,
  progress, outcome, and retry/cancellation semantics shared by all clients.

## Success Criteria *(mandatory)*

### Measurable Outcomes

These are acceptance targets, not claims about an implementation that already exists.

- **SC-001**: For every declared supported 7.x target, all compatibility acceptance cases
  pass across an openBIS → OpenMIS → openBIS → OpenMIS handover cycle, with zero
  unexplained changes or loss of identifiers, values, relationships, permissions, or
  history and no database schema conversion or manual data repair.
- **SC-002**: The agreed access-control matrix yields the same allowed and denied
  outcomes for every tested identity and operation in both applications, with zero
  unauthorized disclosures or accepted writes in the acceptance cases.
- **SC-003**: The supplied BAM metadata model and a second provider fixture are available from
  the catalog with 100% of their defined semantics accounted for and no steward-side
  model preparation. Repeated activation produces zero duplicates; invalid activation
  leaves the prior active model intact.
- **SC-004**: At least 9 of 10 representative researchers, including at least 8 who have
  not used OpenMIS, can create a valid modeled record and link it to an existing object
  within 5 minutes, without facilitator assistance after a 10-minute introduction.
- **SC-005**: At least 9 of the same 10 participants can find a specified record and open
  its associated dataset within 60 seconds; at least 8 rate the core workflow's ease of
  use at 4 or higher on a 5-point scale.
- **SC-006**: With 100,000 representative records and 50 active user sessions, 95% of
  tested browse/detail and ordinary save interactions complete within 2 seconds and
  95% of searches within 3 seconds under documented evaluation conditions. File transfer
  time is measured separately and excluded from these interaction targets.
- **SC-007**: All defined core workflows are completable using only a keyboard and at
  200% zoom, with zero unreachable required actions or unlabeled required controls in
  the acceptance review.
- **SC-008**: All acceptance cases for conflicting edits, denied operations, interrupted
  saves/transfers, and incomplete handovers preserve committed records, produce no
  silent overwrites or duplicate successful operations, and report a truthful outcome.
- **SC-009**: Every available file in the compatibility fixture is retrievable with
  identical bytes by authorized users before and after handover; each unavailable or
  restricted case reports the correct availability/access outcome.
- **SC-010**: A steward can compose a data model by publishing a process definition with
  a workflow and node-level metadata from the supplied BAM metadata model within 15 minutes
  without writing code, then draft a missing-field proposal and obtain
  a review package without modifying the active metadata model. External review turnaround is
  excluded from this usability target.

- **SC-011**: All defined core graphical workflows pass the same acceptance scenarios
  in the browser and the Linux desktop client on the declared supported environments.
- **SC-012**: Every operation in the published public contract has a documented callable
  method and successful/negative conformance cases in both Python and Rust; no workflow
  requires direct database access or an undocumented client-only endpoint.
- **SC-013**: With 1,000,000 representative records, 500 active sessions, and a documented
  mixed workload averaging 100 operations per second, the service meets the SC-006
  interaction targets on the planned four-instance evaluation deployment. Removing one
  instance during the run loses zero acknowledged mutations and produces zero duplicate
  successful effects after recovery. Measurements and remaining bottlenecks are published.
- **SC-014**: All mutable-file lifecycle and snapshot acceptance cases round-trip between
  each target openBIS release and OpenMIS with identical available bytes, preserved
  relationships, and matching access decisions.
- **SC-015**: Every governance acceptance case blocks unreviewed, rejected, stale,
  altered, or falsely attributed proposals through browser, desktop, and both SDKs;
  only the exact revision approved by every affected source authority can activate.
- **SC-016**: Every published-process fixture identifies metadata bindings at every workflow
  node, references approved pinned metadata models, and remains unchanged by subsequent
  catalog updates; composing a data model changes zero underlying metadata model definitions.
- **SC-017**: The same built server/worker, Linux client and SDK artifacts pass the
  configuration and portability cases in the acceptance plan on two isolated deployments
  with different configured roots and endpoints. Runs include an unrelated working
  directory, paths with spaces and non-ASCII characters, and a read-only application
  directory. Packaged clients run without the checkout. No source edits, recompilation,
  fallback to developer paths, or unintended writes outside configured owned locations
  are required. Invalid-configuration cases produce zero research-data changes.
- **SC-018**: All declared module-boundary checks and configuration precedence/isolation
  cases pass. Review accounts for every flagged deployment constant as configuration,
  a documented portable default, or an evidenced compatibility/protocol constant, with
  zero unresolved violations. Required architecture, configuration and relocation evidence
  is included in the release report; setup-only checks cannot complete this criterion.

## Assumptions

### Confirmed Decisions and Scope

- The user selected openBIS 7.0.0 with local patch
  `openbis-7.0.0-openmis-null-array-history-1` as the sole initial implementation reference
  within the requested 7.x family. Version 7.1.0 and other releases are deferred.
  Planning pins the downloaded bundle and patched server separately by SHA-256;
  fixture construction records the patch ID, installer/build identity, database revisions and
  structural fingerprints before any write capability is certified. Bundled API/shared
  Java and Python/JavaScript client sources are confirmed; complete server source coverage
  and the bundle's association with a Git commit remain unverified. Missing source is
  investigated for specific behavior as needed; missing required behavioral evidence
  blocks the affected capability rather than all implementation work.
- The user confirmed controlled switching between applications with one active
  application writer at a time. Multiple researchers may work concurrently in OpenMIS;
  this differs from having openBIS and OpenMIS write simultaneously.
- Full database compatibility means use of the existing database schema and bidirectional
  preservation of stored meaning, including OpenMIS writes. Import/export into a
  different database schema or read-only access does not satisfy this requirement.
- Rust is the user's explicit implementation-language constraint. The existing Python
  environment supports Spec Kit tooling and does not determine the application stack.
- The user requires maintainable structure and portable configuration. Upstream code is
  evidence for compatibility, not a requirement to reproduce its internal organization
  or machine-specific assumptions. Existing scaffolding must be reconciled with these
  requirements before affected implementation tasks can complete.
- OpenMIS provides metadata models; data stewards compose data models by defining workflows
  and their node-level metadata bindings, and propose extensions to reusable definitions.
  BAM maintainers are the review authority for BAM-based additions and changes. This
  source-review requirement is an explicit user constraint for OpenMIS.
- The first feature provides the core workflows above, not a reconstruction of every
  legacy screen, scientific processing tool, or third-party automation. Omitting such
  a workflow does not permit corruption, deletion, or reinterpretation of its stored
  data. Any missing behavior needed for a compatibility case blocks that claim.

### Working Assumptions

- Primary users are researchers, data stewards, and installation administrators.
  Browser and Linux desktop interfaces are optimized for desktop and laptop use.
  Native mobile applications and offline editing remain outside this feature.
- Full Python and Rust APIs means parity with the complete supported OpenMIS public
  operation catalog. Legacy openBIS wire-protocol or pybis drop-in compatibility is not
  assumed; database compatibility remains mandatory.
- Existing identities, roles, and group memberships remain authoritative. New identity
  providers and a redesigned authorization model are outside the initial scope.
- Core interface text initially uses English. Model-supplied multilingual descriptions
  and labels are preserved; a complete translated interface is a separate capability.
- The OpenMIS release/catalog pipeline prepares versioned metadata model artifacts and verifies
  their source provenance. Published upstream releases can be supplied as approved
  catalog baselines; unchanged reuse does not require a separate upstream review for
  each local process. New extensions require explicit source approval before activation.
- Process definitions describe guided research work using existing definitions. This
  feature does not introduce a general-purpose automation engine. OpenMIS stores process
  configuration separately while research records retain native openBIS compatibility.
- A maintainer's explicit approval of the exact reviewed artifact is sufficient; upstream
  merge or release publication is not an additional requirement unless that source's
  configured policy requires it. This does not permit self-attested local approval.
- Automatic instrument parsing and execution of arbitrary legacy plugins remain outside
  this feature's workflow scope.
- Destructive model migrations require a separately defined migration workflow; routine
  installation and updates must preserve existing information.
- Numerical usability and performance targets above are initial acceptance targets.
  Changing them requires an explicit specification update, not an undocumented waiver.

### Dependencies and Evaluation Conditions

- Planning pins a BAM masterdata release or immutable revision and the source inventory;
  fixture construction verifies the complete effective definitions and semantics. A second independent
  model must exercise the same integration capability without BAM-specific assumptions.
- Compatibility evaluation requires representative copies or reproducible fixtures of
  each declared 7.x target, together with required file stores, reference identities,
  groups, permissions, and the supported authentication environment.
- Compatibility cases must cover every stored entity category in the target inventory,
  its applicable value types and lifecycle states, model rules, relationships, and
  history. Data not edited by OpenMIS must also be checked for preservation.
- Error and model-update fixtures must include code conflicts, absent dependencies,
  invalid values, required behavior that cannot be handled, and updates affecting
  existing records. Negative cases are required alongside successful examples.
- Governance fixtures must include trusted source-authority mappings, revision-bound
  review evidence, rejection, requested changes, stale approval, local-admin bypass
  attempts, unavailable verification, and proposals involving multiple authorities.
- Usability participants must represent routine laboratory users and use seeded tasks
  of comparable complexity. Evaluation hardware, network conditions, record mix, and
  the 50-session workload must be recorded so performance results can be repeated.
- Availability of database metadata does not establish availability of file contents.
  openBIS documents these as separate responsibilities, so evaluation needs both the
  database and corresponding content services.
  [openBIS deployment documentation](https://openbis.readthedocs.io/en/7.x/system-documentation/docker/usage.html)

### Source Context

- The openBIS model includes spaces, projects, collections/experiments, objects, datasets,
  flexible object placement, and relationships. These concepts inform the compatibility
  inventory; the simplified UI must not narrow their valid underlying arrangements.
  [openBIS data modelling](https://openbis.readthedocs.io/en/7.x/user-documentation/advance-features/openbis-data-modelling.html)
- BAM masterdata separates generic definition tools from BAM's concrete metadata definitions
  and provides ways to exchange them. It is the reference metadata model package for
  composing research data models in OpenMIS.
  [BAM repository](https://github.com/BAMresearch/bam-masterdata),
  [BAM schema definitions](https://bamresearch.github.io/bam-masterdata/explanations/schema_defs/)
- BAM property definitions carry field presentation and validation information, including
  required status, sections, value types, vocabulary/reference targets, and units.
  Semantic object references have meaning distinct from parent/child provenance.
  [BAM properties](https://bamresearch.github.io/bam-masterdata/howtos/object_types/),
  [BAM references](https://bamresearch.github.io/bam-masterdata/howtos/object_references/)
- openBIS 7.x adds mutable entity files and associated file transactions; file compatibility
  therefore covers more than legacy dataset download and upload.
  [openBIS 7.x changes](https://openbis.readthedocs.io/en/7.x/system-documentation/changelog/CHANGELOG.html)
