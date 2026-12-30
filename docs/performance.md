# Performance evidence

**Reference-environment acceptance is unrun.** The user confirmed that the reference
deployment is unavailable and requested local diagnostics for now. The retained
[performance gate](../artifacts/acceptance/performance.json) records that limitation;
it does not claim SC-006 or SC-013 has passed. The separate local 10 GiB diagnostic
below passed its measured application-payload budget; it does not qualify the
reference environment or full workload profiles.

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
recorded. Full environment verification, warm/cold/loss runs and independently
attributed coordinator/authorization costs remain pending.

The local transfer result supplies actual interruption/resume/cancellation, allocation
and independent readback evidence. It does not replace full reference-environment
qualification. The earlier interactive smoke transferred no payloads; its zero
allocation counters remain unqualified and have not been relabeled as passing.
