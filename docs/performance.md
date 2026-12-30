# Performance evidence

**Reference-environment acceptance is unrun.** The user confirmed that the reference
deployment is unavailable and requested local diagnostics for now. The retained
[performance gate](../artifacts/acceptance/performance.json) records that limitation;
it does not claim SC-006, SC-013 or the 16 MiB per-stream target has passed.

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

The separate 10 GiB test must exercise interruption, resumption and cancellation
while another user's interactions continue. It must observe actual upload/download
payload capacities and verify the conservative per-stream bound at most 16 MiB,
plus durable publication/cleanup and independent native readback. The current smoke
does not transfer file payloads; zero allocation observations cannot qualify memory.
RSS and transport/allocator/kernel buffering remain separate from application payload.
