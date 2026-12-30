# Operation status and cancellation

The authenticated routes are `GET /api/v1/operations`,
`GET /api/v1/operations/{id}` and `POST /api/v1/operations/{id}/cancel`.
They use the shared persisted sessions and current native identity/grant snapshot.
Browser cancellation additionally requires the configured origin and CSRF token.
All status responses are non-cacheable; individual receipts carry their revision ETag.

The control query applies initiating-principal or current instance-administrator scope.
An injected `OperationVisibility` adapter must also resolve every target and result
reference against current canonical authorization and publication protection. Unsupported
kinds and missing adapters hide receipts. Cancellation registration receipts delegate
visibility to their original operation, including after result pruning. The executable
currently has no story mutation/visibility adapters registered. The fenced native
acceptance harness attaches the implemented adapters. Cancellation is advertised only
when its adapter is attached; see [deployment scope](operations.md).

The cancellation endpoint requires a strong If-Match, an Idempotency-Key and a typed JSON
body. Missing preconditions produce 428, malformed requests 400, stale revisions 412,
and a durable decision 409 with `cancellation_too_late`. Existing-key identity is checked
before freshness, preserving same-key retries. Cross-intent keys conflict, including keys
already used by queued jobs. Hidden targets have the same 404 response as unknown ones.

Migration 0012 adds an irreversible cancellation flag and expiring opaque cursors in
the control database. Registration takes the original operation row lock, shared with
the decision writer. It sets the flag and commits its own control-only operation receipt
in one transaction. The receipt's typed result is `operation_status` with the original ID
and its observed state. It confirms registration, not native cleanup. One original request
can have only one fresh cancellation registration; retries retain the original receipt.
This action has no native credentials and remains available during recovery.

The coordinator checks cancellation before business effects and again when recording
the irreversible decision. A registered cancellation forces ABORT; a prior COMMIT prevents
registration. Participant cleanup and result verification remain mandatory. Publication
marks the original `cancelled` and releases its barriers atomically only after cleanup.
Fenced recovery preserves this distinction even when the cancellation was registered
before a crash with prepared participants and no decision. Business failures without a
cancellation flag remain `failed`.

Completed receipts expose validated typed results or an explicit pruned result identity;
failed receipts expose a sanitized Problem. Nonterminal receipts never expose intended
results. The existing seven-day retention and permanent request tombstones apply to
cancellation registration too. Pending worker progress remains durable in job storage;
these routes currently omit the optional progress field rather than assigning a changing
progress snapshot the operation's unchanged revision.

Lists scan at most 1,024 candidates per request with batches of at most 200, apply current
visibility, and look ahead for a visible next item. Hidden records do not supply counts or
continuation markers. Serialized pages and individual receipt reads have an 8 MiB bound;
the row size is checked before payload retrieval in a repeatable-read control transaction.
Cursor tokens contain no target IDs, expire after 15 minutes, and bind principal, administrator
scope, filter and page size. Counts are bounded to 256 cursors per principal and 20,000 per
control store, with bounded expiry cleanup. Exhaustion produces a typed retryable error.
HTTP concurrency/body/deadline settings provide the outer budget. These are policy limits;
no installation roots or endpoints are compiled into the operation implementation.

Tests cover store-level decision races, key identity, stale revisions, access scope, cursor
binding/expiry, real-session HTTP filtering/revocation/pruning, and actual two-database plus
filesystem cleanup and fenced recovery. The latter uses controlled coordinator interruptions;
actual coordinator-child crash acceptance is retained in T032's
[foundation evidence](../artifacts/acceptance/foundation.json).

Run the auth fixture with an explicit `--participant-env-file` for its isolated operation
database as well as `--control-manifest`, `--reference-config`, `--sysroot` and `--output`.
The helper starts the private LDAP fixture, runs both protocol and HTTP suites, and stops
LDAP afterwards. Missing fixture settings fail explicitly.
