# Consistent reads and publication

Every coordinated mutation declares direct write targets and the query domains affected
by its changes. Query domains include relevant lists/searches, history, relationship views
and authorization dependencies. Versioned application adapters own these names and must
use the same domains for reads and writes. HTTP callers cannot choose a smaller scope to
bypass consistency. The future entity/search/file handlers must use this interface before
those capabilities can be advertised.

Admission stores the immutable scope set and advances its durable versions in the same
control transaction as the operation intent, participant declarations and barriers.
Direct write targets remain exclusive until completion. Query barriers are shared: two
unrelated records can be changed concurrently while a search covering both stays blocked.
Versions are permanent and monotonic; removal and recreation cannot produce an ABA gap.
Migration 0010 also establishes direct-target barriers for earlier coordinated work.

`Publication::read_json` supports record, history, relationship and search consumers.
Services first enforce nondisclosing access before entering a barrier wait, then recheck
current authorization inside their bounded native read callback. One control statement
captures installation ownership, resource versions and barrier state. The callback reads
canonical data into a bounded response, and a second statement checks the same versions
and ownership before any response is returned. A write that starts and finishes entirely
during the read still changes the version and invalidates it. Native services must bound
their query results; the publisher additionally bounds serialization, concurrency, waits
and total read time. There is no long-lived control connection or reader lock per stream.

Affected readers wait only within configured limits, then return temporarily unavailable.
An invalidated read is discarded; this layer never reruns an arbitrary callback. Requests
may retry through the normal authorization and query paths. Reads require active OpenMIS
ownership; read-only native inspection before ownership transfer is a separate capability.
During fenced recovery, unaffected reads can continue, but unresolved scopes stay blocked.

`CommittedFiles` receives only an explicit read-only native root and bounded file settings.
Its directory identity must match the immutable control binding. It has no staging/state
root or mutation credentials. `pin_download` resolves authorized metadata under a read
version, opens the expected inode through descriptor-anchored paths, checks the installation
and revalidates the read before exposing a stream. Symlinks, escapes, wrong roots, unsupported
metadata and stale file versions are rejected.

A download serves bounded positional chunks from that same descriptor. Atomic replacement
or unlink cannot change its bytes; the filesystem retains the opened inode. Unexpected
in-place modifications terminate the stream instead of returning a false complete result.
Open streams, concurrent chunk work, chunk deadlines and stream lifetimes are bounded.
Blocking I/O retains its descriptor budget until it actually finishes even if its async
caller disappears. A new range request must repeat authorization and version selection.
Historical path retention and unbound staging cleanup remain transfer lifecycle tasks;
this implementation does not delete committed journals or before-images.

Only an opaque `ResolvedOperation` from native result verification can publish. Under the
current epoch and operation lock, publication verifies the decision, participant outcomes,
write claims, read scopes and intended result digest. One control transaction advances
versions, releases all read/write/path claims and writes the terminal receipt. If any step
fails, all steps roll back. A stale generation cannot use an old proof. ABORT produces a
failed receipt only after cleanup; COMMIT exposes the intended result only after all native
resources are resolved. Existing idempotency tombstones remain permanent.

Tests cover partial publication across two PostgreSQL databases and storage, all four
metadata consumer kinds, pinned downloads, version changes during a read, independent
writes sharing a search scope, failed receipt updates, fenced epoch changes and read/file
capacity/path/lifetime failures. These are foundation library tests. Public reader routes,
full coordinator-child crash executors and the C06–C13 acceptance gate remain required
before enabling the corresponding native product capabilities.
