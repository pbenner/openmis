# Native workload runner

T142's runner, measurement tests and reduced native integrity smoke have passed.
The smoke's separate latency/error target result failed and is retained in
[performance.md](performance.md), which also records the passing local 10 GiB
application-buffer diagnostic. Baseline/scaled reference acceptance remains unrun. Participant scheduling
for T144 is separate; see [the usability protocol](usability/protocol.md).

The canonical policy is [load-profiles.json](../fixtures/manifests/load-profiles.json).
The Rust entry point emits the exact plan and invokes the Python executor with
explicit private fixture bindings. The executor uses the public asynchronous
Python SDK, the existing production HTTP services, durable queue, native
coordinator and physically fenced fixture workers.

## Plans and execution

```sh
cargo run --locked -p xtask -- load --profile baseline --describe
cargo run --locked -p xtask -- load --profile scaled --api-replicas 4 --describe
cargo run --locked -p xtask -- load --profile scaled --api-replicas 4 --terminate-one-replica --describe

cargo run --locked -p xtask -- load --profile baseline \
  --settings /ABS/private/load.json --report /ABS/evidence/baseline-warm.json
cargo run --locked -p xtask -- load --profile scaled --api-replicas 4 \
  --settings /ABS/private/load.json --report /ABS/evidence/scaled-warm.json
cargo run --locked -p xtask -- load --profile scaled --api-replicas 4 --terminate-one-replica \
  --settings /ABS/private/load.json --report /ABS/evidence/scaled-loss.json
```

`--describe` performs no measurement. `--root` selects the checkout explicitly;
otherwise normal xtask workspace discovery applies. `--settings` overrides
`OPENMIS_LOAD_SETTINGS`; `--report` overrides the settings' report field. All
fixture paths and the Python interpreter must be absolute. Keep an interpreter's
virtual-environment path intact, including its interpreter symlink. It must import
the installed OpenMIS SDK and HTTPX from the declared locked environment.

Baseline means 100,000 seeded records, 50 independently issued sessions and one
API. It is a closed-loop workload without a specified arrival-rate target.
Scaled means 1,000,000 records, 500 independently issued sessions and four APIs,
with 100 offered logical interactions per second. Both use a deterministic
weighted cycle: 50% browse/detail, 25% typed search, 15% ordinary property mutation,
10% operation/file metadata. Warm runs have 300 seconds of warmup and a separate
1,200-second measurement window. The loss case terminates the first bound API
at measurement second 600 and continues through the three surviving replicas.

The scaled scheduler offers every planned arrival independently of completion.
Each session has at most one active interaction; a new arrival while that session
is busy is recorded as a failed `session_busy` interaction. It remains in the
offered count, error count and latency denominator. Baseline sessions issue their
next interaction after completion. A final incomplete weighted cycle is retained.

Use `--cold-cache` only with a separately prepared owned-fixture cold-cache receipt.
It removes the warmup and retains the full 1,200-second measurement window. The
receipt must describe what was actually evicted/restarted; it cannot establish
cold caches merely by being named “cold”. Do not drop shared host caches. Keep
cold and warm observations in separate fresh reports.

## Private bindings and seed evidence

The settings JSON has exactly these fields:

| Field | Meaning |
| --- | --- |
| `format` | `openmis.load-fixture/1` |
| `fixture_only` | `true` |
| `python` | Absolute installed interpreter path |
| `inventory` | Absolute native inventory JSON path |
| `sessions` | Absolute private issued-session JSON path |
| `apis` | One or four objects, each containing a private `ready` file path and exact `process` identity |
| `metrics` | Absolute private resource-observer settings path |
| `seed` | Explicit integer workload seed |
| `report` | Fresh absolute report path |

Settings, sessions, API readiness and metric bindings must be regular files with
no group/other permission bits. Redirected input files and duplicate JSON keys are
rejected. Session entries contain `id`, `identity_id` and `token`; IDs and tokens
must be independently issued. Preflight checks each session's native identity,
remaining lifetime, all replicas' capabilities and the common enabled installation
epoch. A session count is not a count of distinct people. Record the actual native
identity/grant distribution; local fixture sessions do not qualify an external
identity-provider deployment.

Inventory format `openmis.load-inventory/1` includes `kind: objects`, the exact
unique `ids`, `type_code`, `mutation_property`, `mutation_kind` (`text` or
`multiline_text`), bounded typed `search_queries` with explicit limits at most 50,
and `file_owners` containing `{kind,id}`. It also names `seed_receipt` and its
`seed_receipt_sha256`. Native seed evidence binds the population digest, actual
count, nonempty mutable-property count, native history high-water mark, native
system identity, installation ID and epoch. The ID digest is SHA-256 of IDs sorted
in PostgreSQL C order and joined with a newline, without a trailing newline.

The maintained `tools/load_prepare.py` makes a fresh physical copy, applies the
exact independently built history patch, provisions a separate control store and
binds a frozen worker. Preparation writes a fresh candidate profile and adapter
file inventory from the checkout, clearing any previous acceptance evidence.
Build the frozen worker from that same checkout. The compiled adapter revision
must match the new inventory. Preparation requires explicit source/scenario settings, patch-build
manifest, output root, container names/mounts and control port. It does not seed a
population or claim compatibility. `tools/load_seed.py` activates the existing
synthetic form metadata, grants the existing fixture researcher USER access to
its workspace, physically hands back to Java, and creates the requested population
through native `createSamples`. It verifies native SQL counts and sampled Java
readback before entering the next OpenMIS generation. Large integers, vocabulary
values, Unicode text, object references and parent relations are represented.
References and parent links use the preceding creation batch, bounding their incoming
counts independently of population size. A single global anchor exceeded the native
record budget at 100000 records; that failed preparation is retained in the performance
evidence. The generator does not relax server budgets to admit the artificial star.

`tools/load_smoke.py` is an explicitly reduced 64-record/4-session/20-second native
integration test. Its `openmis.load-smoke/1` output cannot qualify either full
profile. Full CLI execution rejects reduced record/session/rate/duration plans.

For a complete local warm-profile attempt on a fresh prepared native copy:

```bash
uv run --frozen python tools/load_run.py \
  --settings /ABS/prepared/native-settings.json \
  --root /ABS/prepared/attempt-1 --profile baseline
```

Here `--settings` selects the native scenario settings produced by `load_prepare.py`,
and `--root` is a fresh report directory. The harness shares the file-scenario
installation lock, derives and validates the exact plan from the frozen worker,
seeds the full population through Java, and publishes a small real file for each
metadata-read target through public transfer APIs. It verifies those file listings
using the ordinary load principal before starting persistent record workers.

Persistent load replicas use 64 HTTP slots, 64 publication reads, a 250 ms
maximum wait for an initial publication snapshot, 12 native reader connections
and eight connections per control pool. Each of the two record workers can
dispatch four jobs at once, within the shared eight-job limit. The limit
matches four coordinator slots and four participant connections per worker.
These settings apply to the load fixture only. Production capacity remains
configurable.

The harness issues the full session population, waits for actual search readiness
in the same enabled generation, and then invokes `xtask load` with private generated
bindings. Readiness preparation is outside the warmup and timed measurement windows.
Use `--profile scaled` for the four-API profile; `--terminate-one-replica` selects
its planned loss injection. This harness does not prepare or claim cold caches.

After execution it stops the owned workers, attempts normal physical handback and,
when handback succeeds, checks every latest completed mutation against Java readback
in batches of at most 128 records. The report retains the executor exit code, separate workload and
integrity outcomes, unchanged native schemas, source/build hashes and transitions.
A failed workload stays failed even if integrity checks pass. Exceptions retain
evidence and attempt ordinary handback; unresolved native work still blocks it.
This local harness never marks reference-environment acceptance as passed.
Schema comparison reads bounded native catalogs; it does not scan all research rows
under the separate small-fixture preservation budget. Timed-window completion is
recorded before drain and effect verification, whose failures remain separate.

## Durable mutations and uncertain outcomes

Before sending a mutation, the generator commits its exact body, original revision,
session, target and idempotency key to a private SQLite journal with full synchronous
durability. Disjoint per-session target sets prevent same-target overlap. Sessions
start at evenly spaced offsets within their sets so edits sample the full population
from the beginning. Each session still visits every one of its original targets
before repeating. Updates to related records can still invalidate a revision
precondition and remain failures.
An unresolved target stays reserved. Cross-replica retries preserve the same key,
body and revision; they do not create a replacement business operation.

Mutation latency includes the initial entity read, request, receipt polling and
canonical readback. A completed receipt must identify the target and contain the
same property value as the canonical entity. A client timeout remains a failure
in the timed results even if the server later completes its operation. It does
not cancel server work. After measurement, a separately reported bounded drain
resolves retained uncertain requests using their original keys.
Up to 16 drain tasks share the pending journal and the same 600-second deadline.
A slow receipt occupies one task while others continue checking later keys.
Drain results never change the timed success count.

Independent read-only native checks compare the population digest, one durable
job per acknowledged key and exact per-record history increments. Prepared native
transactions must be absent at completion. Java readback after normal physical
handback is an additional fixture-level check, not an inference from HTTP success.
Unresolved jobs/operations retain the writer generation and block handback;
complete or perform verified fenced recovery before retrying a case.

## Measurements and interpretation

Fresh reports retain private raw interaction and resource JSONL files, the durable
intent journal, source/input hashes, errors, retries and replica-loss receipt.
Raw output has an explicit byte cap; exhausting it fails the run rather than
silently dropping observations. Latency starts at the scheduled arrival, so it
includes generator delay. Histograms use one-millisecond upper bounds and include
failed interactions. Target qualification requires 95% of all offered interactions
in each targeted class to succeed within 2 seconds for browse/detail and mutations,
or 3 seconds for typed searches. File transfer durations are separate.

The async SDK accepts an optional caller-owned `page_executor`. The generator
shares a pool of spawned processes across sessions to validate and convert
successful entity pages without blocking the arrival scheduler. The pool uses
up to 16 workers, bounded by the session count and the CPUs available to
the generator. Only the schema identifier and response body
go to a worker. The SDK checks HTTP status, content type and size locally.
Session state, bearer tokens and error responses stay in the client process.
The same model validation, request deadline and latency measurement cover
the entire decode. Ordinary SDK callers continue to decode inline by default.

For the seeded workload, every type listing and typed score range has matches.
The runner checks each page even after a successful readiness preflight.
HTTP 200 pages with `rebuilding` or `unavailable` status count as failed
interactions under `search_index_rebuilding` or `search_index_unavailable`.
Missing readiness or generation evidence counts as `search_index_unverified`.
A ready page without matches counts as `empty_seeded_page`. These outcomes
stay in the latency denominator and appear in `interaction_errors` separately
from HTTP errors. Ordinary detail reads still verify the requested record ID.

The raw `http_requests` counter counts attempted SDK method calls, including a call
that client-side validation rejects before transmission. It is not a wire-request or
network-packet count. `http_attempt_errors` retains SDK-observed HTTP error statuses
and transport failures. `http_problem_codes` additionally counts bounded machine
codes from typed Problem responses, without details, trace identifiers, headers or
request bodies; invalid codes are classified without retaining their text.
Session/capability preflight occurs outside measured windows.

### Local save timings

The local wrapper joins private worker events to the control database after
normal handback. In `run.json`, `coordinator_timings` reports median, p95 and
p99 milliseconds for completed measurement saves, excluding warmup. Each
worker records the job ID and host timestamp when dispatch starts after
claiming a job and when the coordinator confirms durable admission. The
operation's acceptance timestamp preserves the original enqueue time and
cannot measure admission on its own.

| Interval | Included work |
| --- | --- |
| Queue insertion to dispatch | Queue residence, claiming and scheduling the worker task |
| Dispatch to durable intent | Validation, authorization, admission retries and persistence |
| Durable intent to prepared | Native execution and preparation of the PostgreSQL participant |
| Prepared to completed | Commit decision, resolution, result verification and publication |

These intervals require a shared host clock. The wrapper checks every completed
measurement ID against one dispatch event, one durable intent and one committed
PostgreSQL participant. Missing, repeated or reversed timings fail the report.
The worker log digests are retained with the summary. Worker events contain
no request bodies, tokens or property values. Client-visible save latency
also includes the initial read, HTTP requests, receipt polling and readback.

### Resource samples

Resource observations include:

- PID/start-time/executable-bound CPU ticks, RSS, peak RSS, PSS and I/O counters;
  Live PostgreSQL and generator descendants are included. Shared pages are
  aggregated using PSS.
  Short-lived processes between samples are not represented by these process samples.
  If Linux denies a descendant's counters while it exits, the sampler waits
  up to 20 ms for kernel confirmation through a PID file descriptor. A live
  denial fails the sample. Confirmed exits increment `raced_exits`.
- Private one-second samples from actual SQLx native/control pools. Size, idle and
  configured capacity are observed separately; acquisition wait time and unlisted
  pools are not inferred from them. Sampled peaks can miss shorter saturation bursts.
- Control queue depth/oldest age, database activity/wait classes, cumulative PostgreSQL
  statistics, prepared-transaction count and oldest age, and timing configuration.
  The queue observation also records the search projection step, initial scan
  status, number of pending publications and presence of a publication barrier.
  These point samples cannot determine the status of an individual request.
- Host CPU/memory/pressure, filesystem space, device I/O and network counters. These
  are explicitly host-wide observations, not proof of dedicated service resources.
- Application upload ingress-frame peaks and tracked per-stream producer, queued,
  consumer and scratch-buffer capacities; download frame plus positional-read
  capacities. A conservative sum of component maxima bounds payload retention per
  stream. Process RSS, allocator overhead and HTTP/TLS/kernel buffers are separate.
  Zero observed payload events cannot qualify a transfer-memory test.

Replica termination uses a PID file descriptor after verifying the exact owned API
identity. PID reuse cannot redirect the loss injection to an unrelated process.
No worker or PostgreSQL process is selected for this injection.

The plan's reference environment is 4 vCPU/8 GiB per API, PostgreSQL with
16 vCPU/64 GiB and NVMe, two workers sharing 8 vCPU/16 GiB, and a 1 Gbit LAN.
Local private-socket diagnostics do not establish that topology. Record actual
constraints, storage latency, network placement, coordinator/authorization costs
and cold/warm conditions. T143 still requires full baseline/scaled/loss runs and
the interrupted/resumed/cancelled 10 GiB case with concurrent interactive work.
An interactive-run report never substitutes for the complete performance gate.

## Local 10 GiB transfer diagnostic

Use a fresh physical fixture prepared by `tools/load_prepare.py` with a frozen
optimized worker. Create a separate private file-scenario settings file selecting
`format: "openmis.files-scenarios/1"`, `load_metrics: true`, a per-file limit of
at least 10737418240 bytes, and an explicit preservation budget that includes all
retained fixture content. Keep the fixture's existing absolute bindings and asset
paths. The native AFS service must have the recorded heap/direct-memory resources
needed for independent 8 MiB readback; apply runtime changes through the normal
handover rather than changing a running writer.

Run the scenario with fresh evidence and run identities:

```bash
OPENMIS_SCENARIO_CASE=transfer-large \
OPENMIS_SCENARIO_RUN_ID=transfer-attempt-1 \
uv run --frozen python tools/files_scenarios.py \
  --settings /absolute/private/files-settings.json --size-bytes 10737418240
```

The scenario rejects a partial HTTP chunk, restarts the API, verifies the retained
16 receipts, resumes without resending accepted chunks, publishes all 1280 chunks,
streams a complete public download, cancels another transfer and verifies native
AFS bytes after physical handback. A separate principal performs public searches
throughout; restart errors remain visible in the observations.

With `load_metrics` enabled, immutable payload snapshots are captured before the
restart and after the completed transfer/download/cancellation. Each capture waits
for a server sample newer than the completed activity. The summary retains both
process lifetimes, takes the maximum per-stream component bound, and counts each
process's cumulative events once. Missing upload/download observations, regressing
counters, stalled telemetry or a bound above 16 MiB cannot pass. Whole-process RSS
is retained separately. The case report includes snapshot paths and SHA256 hashes;
its passing result still does not qualify reference hardware or full load profiles.
