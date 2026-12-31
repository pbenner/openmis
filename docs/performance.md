# Performance evidence

**Reference-environment acceptance is unrun.** The user confirmed that the reference
deployment is unavailable and requested local diagnostics for now. The retained
[performance gate](../artifacts/acceptance/performance.json) records that limitation;
it does not claim SC-006 or SC-013 has passed. In the [latest local warm baseline](#warm-baseline-after-the-file-reader-fix),
all 16523 saves completed and the integrity checks passed. Save p95 was
3525 ms and two resource samples were missing, so the local workload failed.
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
before first registration, and the storage resource when present. Object
searches still observe the full object domain. The change leaves write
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
The next timing breakdown should record the claim and admission timestamps.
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
fenced recovery. The third fixture returned to Java independently. Further
qualification requires a passing baseline with complete sampling, the cold,
scaled and loss runs, and coordinator and authorization costs on the reference
deployment.

The local transfer result supplies actual interruption/resume/cancellation, allocation
and independent readback evidence. It does not replace full reference-environment
qualification. The earlier interactive smoke transferred no payloads; its zero
allocation counters remain unqualified and have not been relabeled as passing.
