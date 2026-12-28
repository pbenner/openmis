# Durable jobs and bounded workers

`JobQueue` separates a request awaiting worker validation from an accepted mutation.
API replicas submit typed, normalized input through the control database and never hold
native mutation credentials. Queue submission alone cannot produce HTTP 202: only the
worker's durable operation link establishes accepted intent, allocated IDs, participants
and publication barriers. API routes added later must wait within their request budget
for that link or report the appropriate admission/backpressure outcome.

Queue identity uses the same canonical principal/key/request digest as operations.
Existing operation receipts and existing queued/rejected identities are resolved before
fresh capacity limits. Different intent with the same key conflicts. Requests and claims
are bounded across replicas in PostgreSQL; local task lists are not authoritative queues.
Pre-admission rejections retain a permanent identity and error code while dropping their
payload. Completed jobs similarly discard duplicate request bodies; operation receipts
retain the specified response history and permanent idempotency tombstone.

Workers claim only registered operation kinds, with an explicit worker instance, generation,
attempt and database-clock lease. The queue bounds pending requests and running claims;
each process separately caps its execution slots. Heartbeats renew only live claims and
persist non-regressing progress within an attempt. Expired running work is never selected
as a fresh request, and a database guard prevents renewal or owner replacement within the
same generation. A timeout does not mean that native effects were rolled back.

`Coordinator::execute_job` atomically links the job during operation admission, before
business writes. Participant preparation/resolution, decision recording and publication
check the linked live claim as well as physical generation ownership. A job cannot report
completion until its operation is terminal. Interrupted dispatch retains all native and
publication reservations. The worker periodically reconciles already terminal receipts;
that bookkeeping cannot grant a lease or repeat business work.

After physical database/process/storage fencing, `reclaim_fenced` advances old jobs to the
verified epoch. Unaccepted requests return to the queue and remain blocked until ordinary
admission is enabled. Accepted operations become recovery claims. A recovery claim exposes
the operation ID, not fresh business input; `Recovery` must follow the stored decision.
An earlier completed fence is invalid as recovery authority once another fence attempt
starts in that generation, even before its epoch advances. These checks are shared by
operation ownership, database recovery, storage recovery and job claims.

The server worker dispatches registered handlers with bounded polling, database I/O,
heartbeats, execution deadlines and graceful shutdown. Heartbeat loss or a deadline drops
the local dispatch future and retains the durable claim. Forced shutdown does not certify
physical exclusion: a later controller must still fence the actual writer processes,
sessions and descriptors before takeover. Blocking storage work retains its own leases
and budgets until it ends, as described in [storage-participant.md](storage-participant.md).

All limits are injected through typed configuration. Defaults and precedence are documented
in [the configuration contract](../specs/001-openmis-foundation/contracts/configuration.md)
and [the fixture example](../dev/openmis.fixture.toml). The current executable assembles
the worker in idle mode with an empty native handler registry. Story-specific handlers and
their compatibility gates are unfinished; native mutation credentials are not opened and
production writes remain disabled.

Tests exercise concurrent replica submission/claims, backpressure, principal isolation,
expired leases, monotonic progress, rejected-request replay, database guards, bounded server
dispatch, live renewal and deadline/shutdown behavior. A real two-database/storage operation
is interrupted after COMMIT, its claim expires, the old generation is physically fenced,
and recovery completes it once. These foundation tests do not replace the actual
coordinator-child crash executors and complete C06–C13 acceptance required at T032.
