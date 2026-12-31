# Performance evidence

**Reference-environment acceptance is unrun.** The user confirmed that the reference
deployment is unavailable and requested local diagnostics for now. The retained
[performance gate](../artifacts/acceptance/performance.json) records that limitation.
The [latest local warm baseline](#warm-baseline-with-one-read-slot-per-page)
passed all three latency targets with 100000 records and 50 sessions. All
136758 measured interactions succeeded, including 20514 saves. There were
7195 retryable HTTP 503 responses. Java confirmed all 25770 writes across
warmup and measurement after normal handback. The fourth run's search and
listing counts remain unverified because its runner accepted HTTP 200 without
checking index readiness.
The [replica-loss diagnostics](#short-local-replica-loss-diagnostics) explain
the corrected measurement and its impact on earlier results.
The [latest short replica-loss run](#replica-loss-with-concurrent-property-edits)
returned ready, nonempty results for all 9000 indexed pages under sustained
writes. The previous run returned zero ready pages. All 2700 measured saves
met their target in both runs.
The separate local 10 GiB diagnostic passed its measured application-payload budget.

## Local native integration diagnostic

The measured [smoke report](../artifacts/t142-native-smoke-third/attempt-1/smoke.json)
uses a fresh physical patched native copy, 64 Java-seeded records, four independently
issued sessions, one API, two workers and 20 seconds at four offered interactions/s.
It uses private Unix sockets and unconstrained processes on a shared host. Full
repository checks were running concurrently. This is neither the planned 1 Gbit LAN
nor the specified per-service CPU/memory/NVMe allocation. Actual process, host, pool,
database and storage observations are retained beside the report.

All 80 scheduled interactions were accounted for; 65 succeeded within the measurement
window and two more completed in its tail. Thirteen arrivals encountered an already
busy session. There were 21 retryable HTTP 503 responses across 21 retries; their
cause has not been independently attributed. No failed arrival was dropped.

| Interaction | Offered | Successful | p95 including failures | Successful within target |
| --- | ---: | ---: | ---: | ---: |
| Browse/detail | 40 | 33 | 2091 ms | 75% within 2000 ms |
| Typed search | 20 | 17 | 2148 ms | 85% within 3000 ms |
| Mutation | 12 | 11 | 1414 ms | 91.67% within 2000 ms |
| Operation/file metadata | 8 | 6 | 615 ms | No separate target |

The reduced workload's latency/error target result is **failed**. Its integration
integrity checks passed: all 11 acknowledged mutations completed, each had exactly
one native history effect and matching canonical/Java readback, no duplicate/lost
acknowledged effect was observed, and no prepared transactions remained. Normal
physical handback completed. Five resource samples had no collection errors; source
hashes were unchanged during execution. These are separate outcomes, both retained.

Earlier failed attempts remain inspectable. The first exposed cgroup-dependent PID
discovery in the fixture observer; namespace-based discovery fixed it. The second
exposed an unquoted SDK revision precondition, so no mutation reached the server.
A real SDK regression reproduces that rejection and now verifies exact quoted-header
replay. Both fixtures returned cleanly to Java. No prior failure was overwritten.

## Local 10 GiB transfer diagnostic

The [local transfer receipt](../artifacts/acceptance/t143-transfer-local.json) and
[native case](../artifacts/t143-native-transfer-first/evidence/transfer-attempt-1/case.json)
record a passing fresh-fixture run with the optimized runner in
`artifacts/t143-runner-bin/`. It used one API, an on-demand publication dispatcher,
private Unix sockets and unconstrained shared-host resources. Builds and automated
test suites completed before measurement; dedicated hardware and cold-cache
conditions were not established. The native AFS runtime used 1 GiB heap and direct
memory budgets and two active processors, verified from its actual process after
normal handback. Native executable code was unchanged.

The run rejected a truncated chunk body, retained the first 16 accepted chunks
across API restart, resent none of them, and published all 1280 chunks. Both full
10,737,418,240-byte downloads matched SHA256
`d93ef4d9656f2243ca8e21018e968b99404ba3eb403b4f16d4f12b3777a3e843`.
A second transfer was cancelled without publication. Native database schemas
remained unchanged; the physical ownership sequence was Java 1 → OpenMIS 2 →
Java 3. Measurement sources and the frozen worker were unchanged during execution.

| Stage | Measured seconds |
| --- | ---: |
| Upload including interruption/restart/resume | 305.43 |
| Publication | 31.66 |
| Public streaming download and checksum | 199.92 |
| Independent native AFS readback and checksum | 149.28 |

The two API process lifetimes recorded **745472 bytes (728 KiB)** as the conservative
upload payload bound and **1114112 bytes (1088 KiB)** for download, both below the
16777216-byte target. There were 56273 upload-frame observations, 1282 upload
pipelines and 174080 download-allocation samples. Immutable snapshots taken after
the relevant activity preserve both lifetimes. These application-component bounds
exclude allocator/HTTP/TLS/kernel overhead and the generator's buffers. Whole-service
and dispatcher aggregate RSS was measured separately, peaking at 598360064 bytes.

Another principal completed 1826 public searches; 14 observations occurred while
the service was stopped for restart. No HTTP or transport failures were recorded.
All 1011 stable resumed-upload searches and 682 stable download searches succeeded.
All-attempt interaction p95 was 62.81 ms. This single observer does not establish
the baseline/scaled populations, arrival mix, or latency acceptance criteria.

## Local 100000-record baseline

The first full-baseline preparation seeded 100000 records but did not reach warmup
or measurement. The seed generator had concentrated 33248 object-property references
and 9974 parent links on one anchor. A [read-only diagnostic](../artifacts/t143-baseline-local-first/indexing-readonly-diagnostic.json)
observed `native_read_capacity` for that record and a search checkpoint stuck at the
first object page. The bounded canonical reader rejected it; no incomplete search
projection was treated as ready. The attempt was interrupted during preflight and
returned normally to Java 5. Its failed report and original populated fixture remain
in `artifacts/t143-baseline-local-first/`.

The corrected generator retains the record count, property values and link counts,
distributing links across existing records from the preceding creation batch. A
100000-record regression verifies that each generated record receives at most one
property reference and one parent link. Server capacity limits and workload targets
are unchanged. The retry used a separate fresh physical fixture; native SQL verified
33248 distinct reference targets and 9974 distinct parent targets, each with a maximum
incoming count of one. Its search projection reached ready before warmup.

The [second fixture's run](../artifacts/t143-baseline-local-second/attempt-1/run.json)
used 100000 records, 50 independently issued sessions, one API and two persistent
workers. Sixteen file-metadata targets were published and read by the load principal
before measurement. The exact 50/25/15/10 interaction mix ran for 300 seconds warmup
and 1200 seconds measurement. Builds and automated checks finished beforehand;
private sockets and unconstrained shared-host processes still do not establish the
reference environment. All measurement inputs and the worker were frozen for the run.

Warmup offered 28209 interactions, of which 22441 succeeded. The measured window
offered **90024 interactions**, with 77819 successful completions inside the window
and 49 more in its completion tail. All 12156 failures remain in the denominator.
Baseline is closed-loop and has no separate offered-rate target.

| Interaction | Offered | Successful | p95 including failures | Successful within target |
| --- | ---: | ---: | ---: | ---: |
| Browse/detail | 45010 | 43977 | 185 ms | 97.70% within 2000 ms |
| Typed search | 22507 | 22085 | 194 ms | 98.12% within 3000 ms |
| Mutation | 13505 | 5204 | 7861 ms | 0.111% within 2000 ms |
| Operation/file metadata | 9002 | 6602 | 373 ms | No separate target |

The full local baseline's latency target result is **failed**. Across 501535 HTTP
attempts, the runner recorded 80621 `request_capacity_exceeded`, 11202
`native_read_capacity`, 16734 `operation_unavailable` and 6878
`native_read_unavailable` responses. These bounded machine codes distinguish errors
without retaining Problem details or credentials. They do not establish every
underlying cause.

The fixture has 16 HTTP admission slots, eight publication-read slots and four
connections per listed pool. The API native pool was fully occupied in 154 of 239
successful measurement samples; its service-control pool was full in 33. Worker
pools were never full in those samples. This is occupancy, not measured acquisition
wait. Queue samples reached 62 waiting jobs. API RSS peaked at 383012864 bytes and
the API averaged 1.18 CPU cores across sampled measurement timestamps, including
the completion tail. The control database accumulated 1326768128 temporary-file
bytes over that span; no database deadlocks were observed. Two measurement resource
samples failed collection, so complete resource qualification is not established.
The [resource summary](../artifacts/t143-baseline-local-second/attempt-1/measurement-resource-summary.json)
retains the sampling scope and underlying observations.

Two jobs were observed with expired leases and no linked operation while later
jobs continued processing. Their [read-only diagnostic](../artifacts/t143-baseline-local-second/attempt-1/active-job-diagnostic.json)
preserves the identities and lease state. Ordinary retries cannot reclaim an expired
claim without verified physical fencing. Stale-revision rejections are also retained;
the workload never rebases an uncertain request or changes its idempotency key.

The 600-second drain ended with 7430 canonically verified completions, 328 failed
outcomes, 5044 acknowledged requests still unreconciled by the client and 4368
uncertain intents. A third unlinked claim was retained during drain. All owned API
and worker process lifetimes stopped. Normal handback refused to proceed: generation
4 remains OpenMIS-owned for explicit fenced recovery. The run's full integrity state
is `unrun`, not passed, and independent Java readback was not performed.

A separate [read-only closure audit](../artifacts/t143-baseline-local-second/postrun-audit.json)
observed 12402 completed jobs, 458 rejected jobs and three unresolved claims. Every
completed job matched exactly one native history effect and its original key in the
native property value; 4972 of these completions had not been reconciled by the client.
Schemas and the 100000-record population were unchanged. No prepared transactions
or pending coordinated operations remained. These scoped SQL checks do not resolve
the three claims or establish zero lost effects for every acknowledged request.

The original run and measurement evidence hashes were verified after closure, as were
all 19 load sources and the frozen worker. Exact measured sources are archived in
`artifacts/t143-baseline-local-second/measured-sources/`. Subsequent harness fixes
compare bounded schema catalogs instead of scanning whole native tables, and record
timed-window completion before later drain/effect checks. The original measurement's
`measurement_window_completed: false` is retained: that older flag was set only after
effect verification, although its returned window and raw observations cover all
1200 seconds. A regression now verifies completion reporting across later failures.

### Save failure investigation

The measurement keys in the preserved control database identify 9464 completed
jobs, 174 stale-revision rejections and two unlinked claims. These counts describe
server outcomes for keys that reached the queue. The client also had to observe
the receipt and verify the saved value before its deadline. The median time from
queue insertion to native prepare was 6.91 seconds, already over the two-second
end-to-end budget.

For 172 of the 174 rejections, another notes edit on a linked specimen completed
between queue insertion and rejection. Including the 200 ms before insertion
accounts for the other two. In 81 cases the other specimen held a reference to
the target. Editing notes used to publish an incoming-reference change even
when the reference row was untouched. The other 93 involved an edit to a
dependency of the target, which can legitimately invalidate its revision.

All three unlinked claims across the run overlapped edits by referencing
specimens. The original logs lack the exact worker errors. A temporary lock
failure before admission could leave a running claim without an operation.
The dispatcher now retries transient admission failures under the live claim,
checking for durable work before retrying. It preserves the submitted revision
and key. Exhaustion can reject only a live, unlinked claim. The original
generation still requires verified recovery.

On an isolated copy, PostgreSQL scanned 12883 historical and active jobs for
the pending count. Matching the existing partial index let it inspect just the
three active jobs. Queue lookups also include the installation key. The
[load fixture limits](load-testing.md) were adjusted after observing HTTP,
publication and native pool saturation.

### Short local save diagnostics

These runs use the 50-session closed loop and original interaction mix on
private sockets. They do not establish T143 acceptance. The first run used
12000 records, the original target order, 12 seconds of warmup and 70 seconds
of measurement. Of 1191 measured saves, 1188 completed and 1178 (98.91%)
were verified within two seconds. The p95 was 1812 ms. The three rejections
each coincided with a change to an outgoing dependency. The strict check for
completion of every acknowledged save therefore failed. All jobs reached
terminal states and handback succeeded. A separate audit matched all 1398
completed edits across both windows to native history and Java values. There
were also 63 failed file-metadata interactions during measurement.

The original target order concentrated early writes in adjacent seed batches.
The runner now rotates each session's starting point across the population.
Every session keeps its original target set, and the same timing and failure
rules apply. During drain, one pending receipt can no longer delay an entire
batch. Failed verification also preserves the original error when closing a
partly read SQLite journal.

The [100000-record diagnostic](../artifacts/save-large/result.json) used the
distributed starting points, one API, two workers, 20 seconds of warmup and
90 seconds of measurement. All 50 sessions participated. Both short load runs
used the first optimized worker build. The final build also retries temporarily
unavailable admission lookups and reports a 503 problem on confirmed exhaustion.

| Interaction | Offered | Successful | p95 including failures | Successful within target |
| --- | ---: | ---: | ---: | ---: |
| Browse/detail | 5537 | 5537 | 255 ms | 100% within 2000 ms |
| Typed search | 2766 | 2766 | 298 ms | 100% within 3000 ms |
| Mutation | 1661 | 1661 | 1984 ms | 95.36% within 2000 ms |
| Operation/file metadata | 1107 | 1029 | 1529 ms | No separate target |

Median queue insertion to native prepare took 444 ms. Of the 1661 measured
saves, 1584 finished within two seconds. All 1994 edits including warmup matched
one durable job, one native history change and the expected value in Java.
No prepared transactions or unresolved intents remained. Handback succeeded
and native schemas were unchanged. The 78 metadata failures returned
`native_read_unavailable`. Window lengths, worker
capacity and target order differ from the original baseline. The shortened
measurement cannot establish sustained throughput or close T143.

An independent [controlled contention test](../artifacts/save-lock-diagnostic/result.json)
used a fresh 512-record fixture and the final worker build. A temporary row lock
on the referenced specimen reproduced a running, unlinked save. Releasing it
allowed the original claim to finish once in 842 ms. Holding the lock through
the retry budget produced a terminal `temporarily_unavailable` problem with
status 503. Replaying each key returned its original receipt. Updating the
referenced specimen then invalidated the dependent record's previous revision
as expected (412). All four jobs terminated on their original claims. The two
successful writes produced two native history rows, and Java confirmed both
values after normal handback.

### File-list invalidation during saves

The file reader included the version of the entire object search domain in
each owner's file-list revision. A notes edit on any object advanced that
version. An edit between the reader's initial and final checks could therefore
return HTTP 503 `native_read_unavailable` even when the owner and files were
unchanged. The short run recorded the response code, but no per-request trace
that would identify the cause of every historical failure.

The reader now follows the exact owner and its containing collection. It
still checks permissions, definitions, placement, the FILES dataset even
before first registration, and the storage resource when present. At that
stage, object searches still observed the full object domain. The change leaves write
admission, storage publication and client retries unchanged.

Two fresh 512-record fixtures compared the [previous reader](../artifacts/t143-metadata-old2/attempt-1/result.json)
and [fixed reader](../artifacts/t143-metadata-probe/attempt-1/result.json).
Only `mutations/afs/read.rs` differed among the 103 adapter inputs. Each test
read the file-list ETags of an owner with a file and an owner without files,
then saved notes on a third object and on each owner in turn. Previously,
even the unrelated edit changed both ETags. With the fix, only editing an
owner changed its own ETag. In each fixture all three jobs completed on
their first claims and Java verified the values after normal handback.
An earlier comparison stopped on a transient `operation_unavailable` from
receipt polling. The repeated comparison allowed a bounded retry for that
lookup and needed none.

The fixed fixture also measured authenticated requests over a private socket.
After ten warmups per route and principal, the probe timed 100 sequential
requests per row, rotating the order. The roles endpoint checks current native
grants under the access publication barrier. These end-to-end times include
session verification, transport and response handling. They do not isolate
the CPU time of an authorization decision under load.

| Principal and request | HTTP status | Median | p95 |
| --- | ---: | ---: | ---: |
| Observer session | 200 | 0.746 ms | 0.853 ms |
| Observer roles | 403 | 1.177 ms | 1.515 ms |
| Administrator session | 200 | 0.705 ms | 1.045 ms |
| Administrator roles | 200 | 1.532 ms | 2.127 ms |

### Warm baseline after the file reader fix

The [third fresh fixture](../artifacts/t143-baseline-local-third/attempt-1/run.json)
used 100000 Java-created records, 16 populated file owners, 50 independently
issued sessions, one API and two workers. Search was ready before warmup.
The closed-loop profile offered 32616 interactions during 300 seconds of
warmup and **110150** during 1200 seconds of measurement. Of the latter,
110108 finished within the window and 42 in the 1.027-second completion tail.
The [local summary](../artifacts/acceptance/t143-baseline-metadata-local.json)
checks counts and percentiles against the raw measurements. Read-only
PostgreSQL diagnostics sampled statistics and recent job stages during the run.

| Interaction | Offered | Successful | p95 | Successful within target |
| --- | ---: | ---: | ---: | ---: |
| Browse/detail | 55073 | 55073 | 225 ms | 100% within 2000 ms |
| Typed search | 27538 | 27538 | 257 ms | 100% within 3000 ms |
| Mutation | 16523 | 16523 | 3525 ms | 13.80% within 2000 ms |
| Operation/file metadata | 11016 | 11016 | 275 ms | No separate target |

**Save latency failed.** Only 2280 of 16523 measured saves met the two-second
target. The generator retried 4385 HTTP 503 responses. Saves accounted for
4376 `operation_unavailable` and eight `operation_capacity_exceeded` responses.
One operation/metadata interaction retried `operation_capacity_exceeded`.
No measured request returned `native_read_unavailable`.

**Integrity passed.** Including warmup, all 21416 edits matched their
canonical values, durable jobs and native history changes. There were no
missing or duplicate effects, unresolved intents or prepared transactions.
Normal handback succeeded and Java independently verified all 21416 values.
Native schemas, all 19 measured load sources and the worker digest stayed
unchanged during execution.

The [coordinator timings](../artifacts/t143-baseline-local-third/attempt-1/coordinator-costs.json)
cover all 16523 measurement jobs. Each completed on its first claim with one
committed PostgreSQL participant. The control database recorded the following
elapsed times. Each percentile is computed independently.

| Interval | Median | p95 |
| --- | ---: | ---: |
| Queue insertion to native prepare | 2522.6 ms | 2941.9 ms |
| Prepare to durable decision | 4.9 ms | 12.0 ms |
| Decision to participant resolution | 22.4 ms | 38.3 ms |
| Resolution to operation completion | 18.5 ms | 28.4 ms |
| Prepare to operation completion | 46.4 ms | 70.7 ms |

Most of the delay occurred before native prepare. This interval includes
queueing, admission and native work. The median queue held 29 jobs, with a
peak of 37. All four dispatch slots were occupied in 198 of 237 valid
measurement samples. Neither worker's observed pools filled. The API native
pool filled in 48 samples. These observations cannot separate queue residence
from execution time or attribute the delay to a specific SQL statement.
The operation's existing acceptance timestamp preserves the original queue time.

The shared Linux host reported 64 logical CPUs. Processes used private sockets
without reference resource limits. Both fixture storage roots shared the same
block device. Across the valid samples, host-wide disk counters averaged
0.149 ms per read and 0.262 ms per write, including other traffic. PostgreSQL
I/O timing was off. No database deadlocks were observed.

One warmup sample and one measurement sample reported `PermissionError`,
so resource collection failed. A [separate Linux reproduction](../artifacts/t143-sampler-regression/exit.json)
confirmed that a backend exiting between the memory and I/O reads can cause
this error. The original samples lack the failing path. After the run the
monitor was changed to count confirmed exits separately while preserving
errors for live processes. Both missing samples remain in the report.

### Warm baseline after queue and receipt changes

The [fourth fixture](../artifacts/t143-baseline-local-fourth/attempt-1/run.json)
used the same 100000-record warm profile, 50 sessions, one API, two workers
and 16 file owners. The previous run often filled all four dispatch slots.
Each load worker now has four slots, for eight in total. Production defaults
are unchanged. The previous run also made 196778 SDK calls for 16523 saves.
Each queued receipt poll performed two full record reads to check visibility
even though the response carried no record data.

Queued status checks now repeat the record and dependency authorization
inside the publication boundary without loading property values or definitions
for a response. Hidden and missing records retain the same negative lookup.
Admission and completed results still use full detail checks. In two paired
native reader probes, the median cost fell from 2.072 to 0.493 ms for the
[first 256 records](../artifacts/t143-queue-probe/result.json) and from
1.848 to 0.496 ms for the [next 256](../artifacts/t143-queue-probe/related/result.json).
Each probe alternated call order after 32 warmup pairs, using the same
principal, a real PostgreSQL fixture and a test publication barrier. HTTP and
the durable control store were outside these probes.

The full warm baseline met the save target. The 300-second warmup offered 36990
interactions. Of 131394 arrivals during 1200 seconds of measurement, 131349
finished inside the window and 45 in the 0.785-second tail. The
[independent summary](../artifacts/acceptance/t143-baseline-queue-local.json)
checks each count and percentile against the raw observations. The table
preserves the original runner's classifications. All previous browse and
search success counts are upper bounds because the observations omit page
readiness. Save, history and Java readbacks are independent of this issue.

| Interaction | Offered | Successful | p95 | Successful within target |
| --- | ---: | ---: | ---: | ---: |
| Browse/detail | 65694 | 65694 | 312 ms | 100% within 2000 ms |
| Typed search | 32850 | 32850 | 349 ms | 100% within 3000 ms |
| Mutation | 19710 | 19710 | 1756 ms | 99.94% within 2000 ms |
| Operation/file metadata | 13140 | 13140 | 441 ms | No separate target |

Twelve saves exceeded two seconds. Saves made 93109 SDK calls, including
3849 retries for `operation_unavailable` and three for `operation_capacity_exceeded`.
All 19710 measured jobs completed on their first claims. Across both windows
25259 edits matched their canonical values, individual native history changes
and independent Java readback after normal handback. No duplicate or missing
effect, unresolved intent, prepared transaction or schema change was found.

The worker recorded dispatch start and durable admission for each measured
save. The [timing breakdown](load-testing.md#local-save-timings) combines
those events with PostgreSQL timestamps on the same host clock.

| Interval | Median | p95 |
| --- | ---: | ---: |
| Queue insertion to dispatch | 7.8 ms | 82.3 ms |
| Dispatch to durable admission | 140.5 ms | 169.5 ms |
| Durable admission to native prepare | 113.8 ms | 148.4 ms |
| Prepare to operation completion | 60.6 ms | 109.1 ms |
| Queue insertion to operation completion | 338.2 ms | 441.7 ms |

Median queue insertion to native prepare fell from 2522.6 to 270.8 ms.
The median waiting queue fell from 29 to zero jobs, with a peak of four.
All eight slots were occupied in 10 of 235 measurement samples. There were
no monitoring errors. Both changes ran together, so the end-to-end speedup
cannot be attributed to either change alone. Browse, search and metadata
p95 increased from 225, 257 and 275 ms respectively.

The shared Linux host reported 64 logical CPUs. Processes used private sockets
and shared storage without dedicated CPU or memory limits. The API averaged
0.66 CPU cores and peaked at 389525504 bytes of sampled RSS. Host-wide block
device counters averaged 0.152 ms per read and 0.119 ms per write, including
other traffic. PostgreSQL I/O timing was off.

### Short local replica-loss diagnostics

The [first run](../artifacts/t143-queue-loss/attempt-1/run.json) used four
APIs, two workers and 500 independent bearer sessions for one fixture
researcher. It offered 100 interactions per second on the shared host over
private sockets. This reduced workload used 20000 records, 60 seconds of
warmup and 180 seconds of measurement. The first API stopped at 90.012
seconds. The other three continued serving requests.

The original runner counted all 18000 measured interactions as successful.
Only 17322 finished within the measurement window. The last response
arrived 7.783 seconds later.
The generator was already starting requests up to 3.520 seconds late before
the API stopped. Scheduling delay reached 7.191 seconds overall. It remains
part of every reported latency. All three latency targets failed.

The Python SDK was resolving the same packaged schema paths repeatedly and
walking each decoded response twice after JSON Schema validation. A regression
test reproduced the duplicate parsing of JSON embedded in records. The SDK
now caches schema lookups and checks semantic constraints while constructing
the models. Each response still undergoes structural validation. The full
warm baseline above used the earlier SDK.

In [160 paired decodes](../artifacts/acceptance/t143-sdk-costs.json) after
16 warmup pairs, median CPU time fell from 217.940 to 124.317 ms for a
50-record page and from 4.358 to 2.515 ms for a single record. Each pair
decoded the same synthetic response with both versions, alternating order
and comparing the resulting models. These timings exclude HTTP.

The [second copy](../artifacts/t143-queue-loss2/attempt-1/run.json) repeated
the workload with the updated SDK. The p95 scheduling delay fell from
6527 to 16 ms. Save p95 fell from 7357 to 507 ms. Both copies completed
all 2700 measured saves and verified 3600 edits each including warmup
through native history and independent Java readback. Neither lost nor
duplicated an acknowledged edit.

One warmup resource sample failed with `PermissionError` on the second copy.
The failing path was unavailable. In a separate Linux test, an exiting
child's I/O counters became unreadable while its process state still showed
running in [12 of 12 trials](../artifacts/t143-sampler-queue/before.json).
The updated sampler [confirmed all 12 exits](../artifacts/t143-sampler-queue/after.json)
using PID file descriptors. A denied read on a live process still fails.
The original missing sample remains a failure.

**The search results exposed a measurement error.** Typed search p95 on
the second copy was 35 ms, well below the CPU time to decode the sampled
page. Inspection showed that the service can return an empty HTTP 200 page
while the search index is rebuilding or unavailable. The original runner
discarded page contents and status. The exact counts cannot be reconstructed
for earlier runs. The [corrected runner](load-testing.md#measurements-and-interpretation)
checks every seeded page and retains failures in the original denominator.

### Results with page readiness enforced

The [third copy](../artifacts/t143-queue-loss3/attempt-1/run.json) repeated
the same reduced workload with the corrected runner and sampler. The first
API stopped at 90.005 seconds. The [comparison](../artifacts/acceptance/t143-queue-replica-local.json)
retains all three results, the scheduling delays and hashes of the private
observations. **The corrected workload failed.** Of 18000 arrivals, 8991
succeeded inside the window and nine more in the 0.488-second tail.

| Interaction | Offered | Successful | p95 including failed responses |
| --- | ---: | ---: | ---: |
| Browse/detail | 9000 | 4500 | 55 ms |
| Typed search | 4500 | 0 | 47 ms |
| Mutation | 2700 | 2700 | 651 ms |
| Operation/file metadata | 1800 | 1800 | 85 ms |

All direct detail reads succeeded. Each of the two indexed routes returned
4490 unavailable pages and ten rebuilding pages. No indexed request produced
a ready result, so the 47 ms typed search p95 measures time to an incomplete
response. All saves met the two-second target, including 918 retries after
`operation_unavailable`. Queue insertion to completion took a median of
328 ms and p95 of 387 ms. All 3600 edits including warmup matched native
history and Java readback after handback. No duplicate or lost effect,
prepared transaction, schema change or resource sampling error was observed.

The index was ready before warmup. During warmup it restarted its scan.
All 36 measurement samples showed the scan incomplete at step 334. Pending
publications grew from 842 to 3466. In 35 samples an active publication
barrier also prevented ready results. The service checks that barrier first,
then verifies a complete scan and an empty pending queue. These independent
checks protect against incomplete or unpublished results.

The indexer previously read up to 256 publication events at once and could
restart a full scan when their combined record count exceeded the 128-record
fixture batch. A [read-only sample](../artifacts/t143-queue-loss3/search-observations.jsonl)
found 256 individual object scopes and 256 corresponding class scopes in a
batch. The [batching change](search-development.md) now applies a prefix of
whole operations that fits the limit. A [native regression test](../crates/server/tests/search_projection.rs)
queued 33 deletion events with a limit of 32. The first tick left exactly
one pending. The second drained it without replacing the index generation.

### Replica loss after the index batching fix

The [fourth copy](../artifacts/t143-queue-loss4/attempt-1/run.json) repeated
the corrected workload on a rebuilt release binary. The SDK and load scripts
matched the third copy by digest. One API stopped at 90.001 seconds. All 36
measurement samples showed a complete initial scan. The projection advanced
from step 330 at preflight to 331 by the first measurement sample and stayed
there. The pending queue grew from 848 to 3471 over those samples. All 36
observed an active publication barrier.

**Search availability still failed.** Of 9000 indexed requests, 8965
returned unavailable and 35 returned rebuilding. All 4500 direct reads and
1800 operation/file metadata interactions succeeded. All 2700 saves met
the target with a p95 of 658 ms, including 882 retries for
`operation_unavailable` and one transport retry. The generator retained
all 18000 arrivals. There were no resource collection errors. Queue
insertion to completion took a median of 331 ms and p95 of 385 ms.
After normal handback, Java verified all 3600 edits including warmup.
The history audit found no duplicate or lost effect, outstanding prepared
transaction or schema change.

The batch fix prevented the unnecessary rescan in this run. At that point,
the indexer still checked every record class when reading a small set of
changed IDs. Any active object edit could interrupt that read. Every query
also waited for all publication barriers and the entire indexing queue to
clear. The measured save latency applies to this degraded workload, where
indexed requests returned no records.

### Replica loss with concurrent property edits

The [fifth copy](../artifacts/t143-queue-loss5/attempt-1/run.json) repeated
the 20000-record local diagnostic with 500 sessions, four APIs, two workers
and 100 scheduled interactions per second. Saves changed `FORMS_NOTES`.
Listings selected the specimen type and searches filtered `FORMS_SCORE`.
The [updated indexer and reader](search-development.md) check the changed
IDs and the fields that can affect the query. The [generator](load-testing.md)
used 16 processes to validate page bodies with the same Python SDK model
checks. The timing includes validation and scheduling delay. These changes
were measured together.

All 6000 warmup interactions succeeded. One API stopped 90.006 seconds
into the 180-second measurement. All 18000 scheduled interactions succeeded,
including 4500 listings and 4500 typed searches with ready, nonempty pages.
Of those 18000 interactions, 17972 finished within the window and the final
response arrived 0.523 seconds later.

| Interaction | Successful / offered | p95 | Retries |
|---|---:|---:|---:|
| Browse and detail | 9000 / 9000 | 594 ms | 2 |
| Typed search | 4500 / 4500 | 524 ms | 49 |
| Save | 2700 / 2700 | 336 ms | 88 |
| Operation and file metadata | 1800 / 1800 | 38 ms | 0 |

The 139 retries followed 88 `operation_unavailable` and 47
`native_read_unavailable` responses plus four transport errors. All three
latency targets were met for every scheduled interaction in those classes.
Queue insertion to completion took a median of 166 ms and p95 of 188 ms.
The [local measurements](../artifacts/acceptance/t143-scoped-search-loss5.json)
show a p95 scheduling delay of 13.7 ms. The generator and its sampled live
children used about 8.9 CPU cores on average.

All 36 measurement samples showed a complete initial scan. Publication
barriers were active in 28 samples, the projection advanced from step 1054
to 2891 and the queue held zero to two events. No resource samples failed.
Native history recorded 3600 distinct edits including warmup, with no
missing or duplicate effects and no outstanding prepared transactions.
After normal handback, independent Java readback verified all 3600 values.
The native schema snapshots matched before and after the run.

This diagnostic used first pages on a shared host with local sockets.
The frozen load binary preceded the additional cursor and response ETag
checks, which the [native HTTP tests](../crates/server/tests/search_http.rs)
exercise separately. T143 still requires the reference runs below.

### Full baseline with page readiness enforced

The [fifth local run](../artifacts/t143-baseline-local-fifth/attempt-1/run.json)
used revision `c742fe1`, 100000 records, 50 sessions for one synthetic researcher,
one API and two workers with four slots each. The shared host used private sockets.
Search preparation took 217.5 seconds before the 300-second warmup. During the
1200-second measurement, 7471 of 17146 interactions failed. The
[independent recount](../artifacts/acceptance/t143-baseline-scoped-local.json)
includes retries, scheduling delays and failures in the latency distribution.
The slowdown was already present in warmup. Low-priority compilation and
preparation of a separate fixture overlapped part of the measured interval.

| Interaction | Offered | Successful | Within target | p95 |
| --- | ---: | ---: | ---: | ---: |
| Browse and detail | 8571 | 5288 | 4215 (49.18%) | 10784 ms |
| Save notes | 2573 | 1768 | 115 (4.47%) | 4285 ms |
| Typed search | 4287 | 1027 | 2 (0.05%) | 10772 ms |
| Operations and file metadata | 1715 | 1592 | — | 1911 ms |

Of the 805 failed save interactions, 53 failed on the initial read before
journaling a write. Another 505 had no receipt when the interaction ended,
and 247 had a receipt but lacked confirmation. Reconciliation used the original
keys and verified all 752 journaled requests. The drain took 19.2 seconds.
Across warmup and measurement, all 3151 journaled writes had one native history
effect each. Java verified all 3151 values after normal handback. The native
schemas were unchanged. Reconciliation leaves the measured failures in place.

The service control pool was full in all 240 samples. The native pool was
full in none. The p95 from queue entry to coordinator completion was 221.27 ms
across the 2520 measured writes. The p95 queue-to-dispatch time was 8.82 ms.
During warmup, read-only activity samples showed the control connections
executing candidate queries. The generic type-equality plan estimated one
matching row and joined 100000 before sorting and returning 64. Timeouts also
affected operation lookups sharing that pool.

### Candidate query plans

Revision `84f5c74` keeps query parameters bound and plans candidate statements
with their actual values. For a single positive range ordered only by ID, the
first page can select the matching field IDs before joining revisions and sort
keys. Publication checks, canonical authorization, final matching and cursor
rules stay in place. No native schema or pool-size changes were needed.

After handback, [six alternating pairs per case](../artifacts/acceptance/t143-control-plan-pairs.json)
measured reconstructed statements on the same control projection using read-only
PostgreSQL `EXPLAIN ANALYZE`. Each pair returned an identical 64-row page,
including sort keys and source revisions. These medians cover candidate SQL only.
The range comparisons use plans with bound values on both sides.

| Request | Earlier median | Revised median |
| --- | ---: | ---: |
| Type equality, generic versus value-specific plan | 1051.01 ms | 1.08 ms |
| Score at or above the midpoint | 307.38 ms | 165.24 ms |
| Score at or above the last sixteenth | 564.83 ms | 268.87 ms |

### Warm baseline after candidate planning

The [sixth local run](../artifacts/t143-baseline-local-sixth/attempt-1/run.json)
used the same 100000-record profile with the `84f5c74` release. The service
completed search preparation in 228.5 seconds before warmup. During measurement
the 50 sessions offered 120435 interactions. All three latency targets passed.
The [recount](../artifacts/acceptance/t143-baseline-planned-local.json) keeps
all 2079 failed interactions in the denominators. Low-priority compilation and
separate fixture tests overlapped part of this shared-host diagnostic.

| Interaction | Offered | Successful | Within target | p95 |
| --- | ---: | ---: | ---: | ---: |
| Browse and detail | 60215 | 59254 | 59175 (98.27%) | 1014 ms |
| Save notes | 18066 | 17951 | 17951 (99.36%) | 535 ms |
| Typed search | 30110 | 29113 | 29104 (96.66%) | 1632 ms |
| Operations and file metadata | 12044 | 12038 | — | 122 ms |

One save interaction ended before submission. Another 41 ended without a receipt
and 73 ended after a receipt but before confirmation. All 114 journaled requests
reconciled. Across both windows, Java confirmed all 22700 completed writes,
with no lost or duplicate history effects and no schema changes. The p95 from
queue entry to completion was 209.06 ms across 18065 measured writes.

The remaining HTTP failures included `native_read_capacity`. Each search page
held a publication read slot while each sequential detail requested another
one from the same budget. With just one configured slot, a page could never
load its first record. A separate PostgreSQL regression test reproduced the
rejection. Revision `4c34f26` allows one detail at a time to use the page's
slot, while keeping the per-record and final page checks. A concurrent detail
and an unrelated request still fail at capacity. The native projection test
passed with one active read, including hidden candidates, canonical predicate
checks and cursor continuation. The HTTP search and listing suite also passed.

### Warm baseline with one read slot per page

The [seventh local run](../artifacts/t143-baseline-local-seventh/attempt-1/run.json)
used revision `4c34f26`, the same mix and 100000 freshly seeded records. One
API served 50 independent sessions for a single synthetic researcher over
private sockets. Two workers shared eight dispatch slots. The 64-CPU host
had no reference resource limits. Index preparation took 342.3 seconds
before a 300-second warmup and a 1200-second measurement. No concurrent
project build or separate test suite ran during measurement.

| Interaction | Successful / offered | Median | p95 | Maximum | Target |
| --- | ---: | ---: | ---: | ---: | ---: |
| Browse and detail | 68378 / 68378 | 146 ms | 750 ms | 1551 ms | 2000 ms |
| Save notes | 20514 / 20514 | 394 ms | 494 ms | 746 ms | 2000 ms |
| Typed search | 34190 / 34190 | 802 ms | 1017 ms | 2218 ms | 3000 ms |
| Operations and file metadata | 13676 / 13676 | 47 ms | 107 ms | 316 ms | — |

The [independent recount](../artifacts/acceptance/t143-baseline-serial-local.json)
verified the source and executable hashes, request counts, every measured save
against the intent journal, and the reported latency percentiles. Indexed pages
required a ready generation and nonempty results. Of 136758 offered interactions,
136708 succeeded within the window and the remaining 50 completed within
491 ms of its end. Each met its own applicable deadline including retries and
scheduling delay. The 35037 warmup interactions also had zero failures.

Of 224954 measured HTTP attempts, 6921 returned `operation_unavailable` and
274 returned `native_read_unavailable`. All 7195 retryable HTTP 503 responses
resolved within the interaction budget. There were no `native_read_capacity`
responses. No job needed recovery. All 25770 journaled writes across both
windows had exactly one native history effect. Java verified every final value
after normal handback and the native schemas were unchanged.

For the 20514 measured writes, the p95 from queue entry to dispatch was 9.45 ms,
dispatch to durable intent 104.99 ms, intent to preparation 77.55 ms, and
preparation to completion 30.33 ms. The separately measured end-to-end
coordinator p95 was 207.58 ms. These intervals include work around the
authorization checks. They do not isolate authorization cost.

All 239 resource samples succeeded. The API averaged 4.323 CPU cores and
peaked at 387690496 bytes sampled RSS. Each worker averaged about 0.19 cores.
The service control pool was full in 208 samples and the native pool in 102.
These samples measure occupancy. The API's observed CPU use exceeded the
four cores allowed on the reference deployment, so this run cannot establish
that deployment's latency or scaling results.

## Required remaining runs

The canonical policy in [load-profiles.json](../fixtures/manifests/load-profiles.json)
requires 100000 records/50 sessions/one API for baseline, and 1000000 records/500
sessions/four APIs/100 offered interactions per second for scaled. Warm cases require
300 seconds warmup plus 1200 seconds measurement. Keep separately prepared cold-cache
cases separate. The loss case terminates one API halfway through measurement and
continues with three survivors. [Runner documentation](load-testing.md) describes
input evidence, durable retries, exact denominators and measured resource scope.

Reference conditions are 4 vCPU/8 GiB per API, PostgreSQL 16 vCPU/64 GiB with NVMe,
two workers sharing 8 vCPU/16 GiB, and a 1 Gbit LAN, with actual storage latency
recorded. The second fixture's three retained claims still need verified
fenced recovery. The third through seventh fixtures returned to Java independently.
The reference warm and cold baselines, scaled and replica-loss runs, and their
coordinator and authorization costs remain outstanding.

The local transfer result supplies actual interruption/resume/cancellation, allocation
and independent readback evidence. It does not replace full reference-environment
qualification. The earlier interactive smoke transferred no payloads; its zero
allocation counters remain unqualified and have not been relabeled as passing.
