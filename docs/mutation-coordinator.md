# Mutation coordination and restart recovery

The trusted worker assembles `Coordinator` from an injected control store, the active
generation, complete PostgreSQL/storage inventories and explicit admission/concurrency
limits. No library reads environment variables or assumes deployment paths. Native
credentials and writable roots belong to these workers, never API replicas or clients.
The configured database inventory must match the verified installation manifest;
storage assembly rejects omitted registered roots and overlapping root paths.

Application services implement `Mutation`. Fresh validation holds native row locks in
canonical resource order and returns allocated IDs, affected resources and staged storage
changes. Replay lookup precedes this validation. One control transaction persists the
operation and all participant identities, reserves prepare capacity and durable write/path
claims, and establishes the accepted identity. Every native full transaction ID is stored
before `apply` receives its write connection. Services must recheck current authorization,
source approvals and invariants in `before_prepare` while retaining their native locks.

Bulk staging finishes before preparation; the coordinator never copies whole payloads
while preparing metadata. All participants must prepare before the independent immutable
COMMIT decision. Rejected business work rolls back native transactions and records ABORT.
An interruption or uncertain failure retains the operation for resolution. A COMMIT
decision is never converted to ABORT. `resume_decided` follows an existing decision in
the active generation without invoking application writes again.

Resolution checks each participant's actual outcome, then calls the read-only
`ResultVerifier` for domain-specific native result checks. The opaque `ResolvedOperation`
is evidence for the publisher, not a completed operation or a successful HTTP response.
Write and storage claims remain held. Failed verification preserves the decision and
returns a recovering operation. [Publication](publication.md) verifies that proof before
exposing the result and releasing all claims in one control transaction.

`Recovery` requires a completed physical fencing record for the current blocked generation.
It verifies every configured database and storage participant. Its database identity has
only explicit SET access to the retired NOLOGIN owners; it exposes no business-write or
prepare interface. It checks cluster identity and rejects prepared transactions belonging
to retired owners that are absent from durable intent, including identity/XID mismatches.
Unknown work stays untouched for investigation. Recovery without a decision chooses ABORT
only after independently observing every declared database and checking storage before-images.
An existing decision is replayed exactly, including interrupted storage renames.

Admission stays blocked throughout recovery. Epoch checks complement the physical exclusion
in [writer-fencing.md](writer-fencing.md); they cannot replace it. Inaccessible resources,
unknown outcomes, contradictory native transactions and missing storage artifacts cannot
authorize completion. No public boolean or status request can manufacture a decision,
ownership or resolution proof.

Integration tests use two PostgreSQL databases, actual local filesystem objects and a
managed process holding a writable descriptor. They cover normal commit/abort, repeated
resolution, verification rejection, inventory omissions, conflicting claims, seven durable
interruption points and deliberate contradictory/undeclared prepared work. The managed
process is physically retired, database logins/sessions are fenced, and the original
business callback count is unchanged during recovery. Coordinator interruptions here use
trusted test callbacks; actual coordinator-child crashes and the complete C06–C13 CLI
acceptance gate remain required separately. Retained incident fixtures are intentional.

This foundation does not enable native mutation endpoints or certify openBIS compatibility.
