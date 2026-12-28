# Compatibility and handover API

The five management routes require a current native instance administrator grant.
Browser mutations also require the existing same-origin CSRF checks. All responses
use `no-store`; resource reads return strong ETags. Unpublished native access changes
block authorization, and ownership/access-version races require a retry.

`POST /api/v1/compatibility/assessments` selects a profile registered by trusted
local assembly. The server recollects all three native database catalogs and obtains
artifact, runtime and storage observations from its local collector. These inputs
cannot be uploaded through the public API. Unsupported profiles fail explicitly.
`include_storage: false` omits storage evidence and cannot produce certification.
A report with missing acceptance evidence never advertises certified capabilities.

`GET /api/v1/compatibility` returns the latest immutable report. It is an observation
at assessment time, not proof that the installation is still unchanged or entitled
to write. Local handover activation performs its own fresh assessment after fencing.
The report and its durable operation receipt are recorded in the same transaction.
Assessment at epoch zero is permitted; it grants no writer generation.

`POST /api/v1/handovers` requires a stored report reference and the current expected
epoch. The initial physical legacy generation must first be enrolled by the local
operator. The request creates the existing durable handover record and closes new
native admission. It does not kill processes, grant logins or activate OpenMIS.

`GET /api/v1/handovers/{id}` returns the recorded transition, required checks,
verified checks and operator blockers. Private inventories, credentials and evidence
payloads are not included. `PATCH` requires its exact strong ETag and supports:

- `record_evidence`: retain bounded notes for independent verification. Notes never
  count as verified checks; references are neither fetched nor executed.
- `advance`: durably register a request for the local controller. Completion of this
  operation means the request was recorded. The handover itself remains pending
  until the operator performs physical retirement, settlement and fresh assessment.
- `abort_before_activation`: block the transfer and keep admission closed. Restoring
  a writer requires a new verified transfer; abort does not restore credentials.

Every mutation requires an idempotency key. Identical retries return the same
operation before stale resource preconditions or unavailable collectors are checked.
Changed inputs conflict. Current authorization is always checked, including operation
polling and replay. Action effects, the immutable decision and the completed receipt
commit together in the separate control database; representation failure rolls back
all three. Completed management receipts do not block their own handover drain.

Migration `0017_management.sql` adds the immutable report catalog, operator-advance
request timestamp and explicit control-only receipt identity. Only these management
operations can have epoch-zero receipts; they cannot acquire native participants.
Native operation and participant generation checks remain positive. No native schema
migration or native data write occurs through these routes.

Trusted embedding uses `CompatibilityServices::new` and `AssessmentSource::new`.
The source requires explicit catalog readers and a `LocalObservations` collector;
collectors must freshly inspect their configured resources. Public profile IDs never
become filesystem paths, remote URLs or executable names. Collection has a bounded
concurrency slot and deadline, and SQL catalogs retain their own read-only budgets.
The default executable supplies management/report viewing but registers no assessment
collector until its installation profile is assembled. Its capabilities therefore
omit assessment creation in that configuration; no synthetic report is substituted.

`tests/contracts/compatibility_http.rs` covers real authentication, native grants,
all three native catalog reads, replica replay, missing acceptance/storage evidence,
stale revisions, untrusted evidence, closed-admission aborts, transaction rollback,
immutable receipts and publication barriers. Non-SQL observations are fixture inputs
in this test; the result does not certify fresh host collection or a Java handover.
Physical controller evidence is documented in [handover.md](handover.md).
