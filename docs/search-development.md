# Search projection development

T095–T097 provide typed comparison rules, private derived storage, bounded indexing
and HTTP search/listing services. The final US4 native, recovery and graphical
acceptance remains T109. Production compatibility and performance qualification
remain separate gates.

Run the configured server and worker processes against the same control store and
native installation. The server attaches authenticated `POST /api/v1/search` and
indexed `GET /api/v1/entities/{kind}`. The worker maintains the projection through
read-only native transactions; native mutation dispatch retains its separate
compatibility gate. Multiple workers serialize index work with expiring claims.
Normal shutdown cancels the index loop; an interrupted batch remains atomic and a
future worker can reclaim its checkpoint. Idle polling does not change the public
view revision or reread native records.

`[search]` accepts the following portable defaults, also shown in
`dev/openmis.fixture.toml`: `batch_size=32`, `lease_seconds=120`,
`poll_interval_ms=1000`, `max_scan=8192`, `max_native_bytes=8388608`,
`max_response_bytes=8388608`, and `deadline_seconds=30`. The normal configuration
precedence applies; for example `OPENMIS_SEARCH_BATCH_SIZE` overrides the file.
The lease must cover three search deadlines, the scan budget must cover a full
maximum page plus lookahead, and byte budgets must be at least 1024. HTTP search
responses are capped at 8 MiB; individual index SQL queries also have a 5-second
safety deadline. Configuration errors are reported before service assembly.

Search returns `EntityPage` directly and does not create an operation receipt or
require an idempotency key. A ready indexed page contains `page.index_generation`
and `page.index_status="ready"`. During rebuilding/unavailability, the page has no
items, no continuation and the corresponding non-ready status. That response is
not a completed empty search. Direct identifier reads remain usable during rebuild.
Cursor query/principal validation precedes generation checks even during rebuilding.

Listing `filters` and `sort` are percent-encoded JSON using the same filter object
and sort-term array as POST search. `type_code` and `location` are shorthand text
equality predicates and combine with `filters` through AND. Duplicate parameters,
duplicate JSON members, invalid types/operators, and ambiguous page limits fail.
Queries must fit the shared cursor scope budget (8192 serialized bytes including
installation and route identity); this is checked before candidate reads.

Run the control-store initializer before deploying the updated API and workers.
Migration 0028 creates the projection and 0039 adds property publication revisions.
Both leave the native database schema unchanged. Historical evidence databases
are never migrated automatically. Runtime connections use the existing separate
control credential. Native index reads use
read-only transactions and the injected publication boundary. The source adapter
is specific to openBIS 7.0.0. Unredacted source records are private worker inputs.

The application composition boundary constructs `IndexSource`, `ProjectionWorker`
and `ProjectionReader` with explicit pools, publication/access services, batch,
lease, byte, scan and deadline limits. `tick()` performs one bounded batch and
retired-row cleanup. It can resume persisted scan checkpoints after a restart.
Only a current claim may publish a batch; token, step, writer epoch, lease expiry
and legacy invalidation revision are checked. Old generations become unavailable
atomically and are removed in bounded batches. This avoids a large deletion in
the handover transaction.

Completed native publications enqueue exact operation identities in the same
control transaction. Pending, aborted and rolled-back operations do not enqueue.
Acknowledgment deletes only the selected events, so an event committed later with
a lower ID cannot be skipped by a high-water mark. Record events refresh or delete
affected documents. A burst of small changes drains in batches of whole
operations. Repeated record IDs count once toward the batch size. A single
operation exceeding that size still requires a replacement scan, as do
definition, permission, organization and unrecognized native scope changes.

All indexed reads require a completed scan and a stable writer epoch, index
generation and legacy revision. Capabilities and free-text queries also require
an empty publication queue and no active barriers. Typed filters and ordering
depend on the properties they use, including predicates under negation. For
example, a notes edit can proceed while users filter on score and sort by ID.

The native planner identifies an edit to a single property on one existing
record only when it leaves placement, metadata and references unchanged.
It retains the existing class and record barriers. Older events and broader
changes block every query. A completed publication advances a durable revision
for its property or for all queries in the same transaction that queues the
event. A page rechecks the relevant revisions even if a worker has already
removed the event. An edit that can change membership or ordering therefore
invalidates even an empty page.

Delta workers check the affected record IDs, access and definitions before
and after reading the native snapshot. Full scans still check all classes.
For search pages the reader pins candidate versions through the final check
and rechecks canonical permissions, dependencies, ordering and predicates.
One page holds one active-read slot. Its record reader borrows the page
permit exclusively and can check only one record at a time. Each record
keeps its own dependency snapshot and completion check. The page retains
its original deadline and ownership checks, including when a record is hidden.
An active write on a returned record can prevent release even if it changes
only an unfiltered field. Candidate counts stay private. Exceeding a scan,
byte or deadline limit fails the request. Direct record lookup remains
independent of this projection.

Comparison keys use a versioned byte encoding; database collation and floating
point do not define numeric ordering. Prefix indexes have bounded key width, but
full keys define comparison. Arrays/JSON have normalized exact equality keys.
The candidate statement uses bound parameters and a new PostgreSQL plan per
execution. Reusing a generic plan across very different filter values can make
a common type lookup join and sort an entire generation for a small page.
For an initial page ordered only by ID, a single non-reference range over one
record kind can select matching field IDs before joining revisions and sort
keys. The field primary key guarantees at most one hit per ID. Subsequent
pages, additional predicates, free text and other sort orders use the general
query. Both paths recheck projection readiness, and the server still checks
access and evaluates the filter on each canonical record.

Reference predicates remain conservative candidates under both positive and
negative boolean expressions because access checks can redact targets. Their
actual truth is evaluated on the canonical record. Reference-valued sorting is
not supported. Free-text matching is a case-sensitive substring over ID and scalar
text, multiline text, hyperlink and XML fields; it does not inspect reference IDs,
JSON internals, private storage paths or inferred labels.

Component checks:

```bash
source dev/environment.sh
cargo test --locked -p openmis-domain --test search-rules
cargo test --locked -p openmis-server --lib search::
```

For `openmis-coordination --test search_projection`, prepare a **fresh separate**
control fixture using `tools/control_fixture.py prepare`, then run its
`test --suite search-projection` command with the same explicit reference config
and control manifest. The test requires the fixture's migration/runtime settings;
missing configuration fails. It uses synthetic operations and simulated ownership
changes solely in that control database. It tests SQL ordering against domain
comparison, cursor anchors, event atomicity, late events, lease fencing and epoch/
legacy invalidation. It never authorizes or launches a native writer.

For native adapter integration, prepare the disposable metadata database template
described in [governance development](governance-development.md). Then run:

```bash
OPENMIS_MODEL_WRITE_FIXTURE="$MODEL_WRITE_MANIFEST" \
  cargo test --locked -p openmis-server --test search_projection
```

The test clones the template into new native/control databases. It checks full
projection scan, canonical paging for administrator and observer, rejection of an
injected false projected match, deactivated-user denial, and a delta refresh from a
controlled completed-event notification. A burst of 33 deletion events with
a batch size of 32 must leave one pending after the first tick and drain on
the second without changing the generation. This does not replace coordinated mutation,
physical handover, browser, performance or production qualification. The external
tests are registered in `make test-integration`; `make check` runs component checks.
The `openmis-server --test search_http` target uses the same native-copy manifest
and real controlled sessions to check public search/listing, opaque cursor binding,
malformed queries, empty-ready versus incomplete states, generation invalidation
and direct lookup during rebuild. It also checks unrelated and matching record
barriers, property-dependent ordering and negation, edits that drain mid-read,
and pending changes to continuation anchors.

The T109 physical-copy fixture also runs the `search-predicates`, `search-cursors`
and `search-authorization-readiness` scenarios with explicit
`OPENMIS_FILES_SETTINGS`. It tests actual coordinator publication and exclusive
Java/OpenMIS handovers. The readiness case disables only the fixture's background
projection scheduling and invokes bounded steps of the same production worker.
The `background_projection` setting and `search_projection` worker action are
fixture controls, not public API or production configuration.

Public entity listings use indexed search whenever it is attached. Independent
expected results therefore come from a private native ID inventory and direct,
authorized record reads. The fixture records a deliberately untrue derived code,
checks that the canonical predicate excludes it, and restores the exact derived
row. It also checks native workspace access changes, hidden reference targets,
queued versus completed publication and generation invalidation. It never writes
fake completed operations or returns manufactured search responses.
