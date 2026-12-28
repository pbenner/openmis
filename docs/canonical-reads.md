# Canonical native reads

T041 provides an internal typed reader for spaces, projects, collections, objects
and datasets. HTTP handlers and public cursor encoding remain later tasks. Native
values, lifecycle flags, placement, attribution and storage metadata come from the
versioned readers; no JSON/number/string coercion is added by this service.

The compatibility crate owns authorized query selection and native mapping. Its
`ReadBarrier` interface is implemented by `Publication` in the coordination crate.
This keeps control-store SQL and publication ownership out of the native adapter.
Read settings and connections are injected; the reader discovers no paths or
environment settings.

## Read sequence

1. Validate identifiers and page limits, then load the current native identity and
   grants in a read-only repeatable-read transaction. Check record scope and every
   referenced object, container, collection or dataset owner whose identity would
   be exposed. Missing and denied detail requests both return `NotFound` before
   entering a publication wait.
2. Obtain a bounded publication permit for the selected records and references,
   definition/access state and, for listing, the query domain. The visible
   lookahead record used to establish a next page is protected too.
3. Reload access and repeat selection inside a fresh protected native snapshot.
   Changes between selection and admission fail explicitly. Check cumulative native
   record, property, storage-copy and definition sizes before materializing them.
4. Read typed records and combine their native revisions with effective definition
   revisions and publication versions for that record, its dependencies, access
   and definitions. Query scopes and unrelated page members do not enter a record's
   revision: listing and detail must produce the same edit precondition. Complete
   the control-store version/ownership
   check before returning any result. Failure, cancellation or deadline expiry
   releases the concurrency permit without exposing partially checked records.

No returned record is a mutation permit. The publisher still owns HTTP serialization
and its separate output-byte budget. T049 must map these internal entities to the
public DTOs and apply that wire-response budget.

## Pagination and limits

Canonical browsing uses native technical-key ordering internally. It scans a bounded
number of candidates and skips denied records without returning their identifiers
or counts. Exhausting the scan budget before establishing a visible next page is a
capacity error, not an empty continuation page based on hidden records.

The internal cursor binds the principal, entity kind, last visible key and query,
definition and access revisions. Its revision excludes the particular records on a
page; otherwise moving to the next page would invalidate every cursor. Changed
query versions cause an explicit stale-cursor error. Public opaque serialization,
search projections, typed filtering and alternate sorting are separate transport
and search tasks; these internal browse functions do not claim those capabilities.

Page size is at most 256; candidate scans, cumulative native bytes, reference sets,
concurrent reads, publication waits and the overall request deadline are bounded.
Native metadata and publication snapshots remain on their respective database
connections. No legacy migrations or writes occur in these queries.

## Mutation integration

T042 and later mutation participants must reserve all affected direct-record and
query-domain resources using `record_resource` and `query_resource`. Definition or
access changes must also reserve `DEFINITION_RESOURCE` or `ACCESS_RESOURCE`.
The same names are used by the actual control-store publication implementation;
inventing a second naming convention would bypass read protection.

The service assumes verified application-family ownership and complete mutation
participation. Handover and full native mutation interoperability remain later
acceptance gates; the isolated control tests do not certify them.

## Evidence

`--suite records` on `tools/control_fixture.py` runs four native query groups,
including exact integer preservation, all-kind pagination, pre-wait denial,
before/after publication failures, lookahead protection and byte limits.
`--suite canonical-reads --participant-env-file <absolute-private-environment>`
runs actual control-store permits and native-reader integration, including epoch
and version changes, concurrency capacity and cursor invalidation. The latter uses
a fresh control-only database in the existing isolated control cluster. Native
schema preservation is checked by the runner. Evidence is recorded in
`artifacts/acceptance/t041.json`.
