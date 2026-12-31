# Implementation status

Updated 2026-12-31. **145 of 150 tasks completed: T001–T142, T146–T148. US2 governance acceptance is recorded in `artifacts/acceptance/us2.json` for the implemented HTTP, browser and native metadata interfaces. US3 browser/native acceptance is recorded in `artifacts/acceptance/us3.json`; US4 search/files acceptance is recorded in `artifacts/acceptance/us4.json`. US5 collaboration acceptance is recorded in `artifacts/acceptance/us5.json`. US6 browser/packaged desktop acceptance is recorded in `artifacts/acceptance/us6.json`. T139 SDK acceptance is recorded in `artifacts/acceptance/sdk-parity.json`. T140 recovery acceptance is recorded in `artifacts/acceptance/replicas.json`. T141 combined US7 acceptance is recorded in `artifacts/acceptance/us7.json`. A fresh isolated native runtime is available. T054's nine native story groups (30 cases) and 21 recovery scenarios remain historical core-record evidence; full production qualification remains T150.**
Release-bundle inspection and the isolated native AS/DSS/AFS fixture are verified.
Native seeded lifecycle observations pass; shared wire/configuration/boundary tests are
registered. The wire, architecture, configuration and read-only server foundation now pass.
The release tarball remains the baseline; a full Git/Software Heritage tree is optional.
Product workflows and full native compatibility remain unfinished. The sections below record each task’s completion-time scope; later sections supersede earlier unfinished-status notes.

On 2026-12-30, the user confirmed that T144 participants still need scheduling.
The protocol requires ten representative researchers, including at least eight new
to OpenMIS, and a steward. The task cards and automated rehearsal are ready. Observed human
results and dependent acceptance gates remain pending until sessions occur.

The user also confirmed that the reference deployment is unavailable and requested
local diagnostics for now. T143's reference-environment performance qualification
remains pending; local observations must retain their actual topology and limits.

## T143 local warm baseline and search fixes

The [latest local results](../../docs/performance.md#warm-baseline-with-one-read-slot-per-page)
cover the complete 100000-record warm baseline with 50 sessions. The first
readiness-checked run exposed a generic PostgreSQL plan that joined an entire
generation before selecting a small page. Revision `84f5c74` uses bound-value
plans and selects the first ID-ordered range page before joining record data.
That run met the latency targets but retained 2079 failed interactions.
A one-slot regression then reproduced a second capacity request while reading
each candidate. Revision `4c34f26` shares the page's slot across sequential
reads and preserves per-record publication and access checks.

The [final local diagnostic](../../artifacts/acceptance/t143-baseline-serial-local.json)
verified all 136758 measured interactions, including 20514 saves. Browse/detail,
save and typed-search p95 values were 750, 494 and 1017 ms. The workload
retried 7195 HTTP 503 responses. Java verified all 25770 journaled writes from
both windows after handback, with no lost or duplicate history effects.
The shared host averaged 4.323 CPU cores for the API, above the reference
allocation. T143 stays open for the required reference profiles and cost
attribution. The earlier failed runs and the second fixture's three unresolved
claims remain recorded.

The final `make check` passed 393 Rust and 2155 Python tests, with 73 external
Python cases deselected. Separate PostgreSQL, native projection and HTTP search
tests passed. The [readiness report](../../artifacts/acceptance/readiness-t143-planning.json)
verified 98 coverage entries and 384 operation/client outcomes. Ten gates
passed. Performance, usability, accessibility, configuration and final validation
are unrun. Compatibility remains uncertified.

## Earlier T143 local baselines and retained claims

`tools/load_run.py` now orchestrates an exact warm profile on an explicitly prepared
fixture: shared ownership lock, bounded Java seeding, real file-metadata targets,
search readiness, frozen inputs, full timing, and independent readback after normal
handback. Final report hashes bind the finished progress file. HTTP observations
retain bounded Problem codes without private details or credentials.

The first 100000-record seed concentrated 33248 references and 9974 parent links on
one record, which exceeded the bounded canonical reader and prevented index readiness.
That preflight failure returned normally to Java 5 and remains retained. The corrected
generator distributes links across existing records from the preceding batch. A
100000-record regression and the second fixture's native SQL both verified maximum
incoming counts of one, with unchanged total link counts. No server limits were raised.

The second fixture completed 300 seconds warmup and 1200 seconds measurement with
100000 records, 50 sessions, one API, two workers and the required traffic mix.
Its 90024 measured interactions included all failures. Browse/detail and typed search
met their timing targets; mutation p95 was **7861 ms**, and only **0.111%** of offered
mutations succeeded within two seconds. The local baseline therefore failed.
[Performance documentation](../../docs/performance.md) records the full table,
capacity errors, pool observations and two failed resource samples.

Two claims expired without linked operations during measurement, and another retained
claim appeared during bounded reconciliation. Lease expiry does not authorize reclaim;
these jobs require verified fencing and recovery. No request has been rebased,
resubmitted with a different key or marked complete to force handback. Full native
integrity and normal handback are not established for this attempt.

The 600-second drain ended with 7430 client-verified completions, 328 failed outcomes,
5044 acknowledged requests awaiting reconciliation and 4368 uncertain intents. All
owned API/worker lifetimes stopped; normal handback refused unresolved work and retained
OpenMIS generation 4. A separate read-only audit found 12402 completed jobs with exactly
12402 matching native history effects and values, 458 rejected jobs and three unresolved
unlinked claims. Schemas/population were unchanged; no prepared transactions or pending
coordinated operations remained. This does not qualify every acknowledged request or
replace independent Java readback. The failed run and original source archive are retained.

Post-run fixes restrict the load harness's schema comparison to bounded catalogs, so
the full population does not exceed an unrelated whole-table preservation budget.
Timed-window completion is now recorded before drain/effect verification; the original
failed measurement remains unchanged. Both fixes have regressions and the new schema
comparison matched the original schema fingerprints on the retained native fixture.

Before measurement, `artifacts/t143-baseline-full-check-second.log` passed **382 Rust
and 2108 Python tests**, with 73 external Python cases deselected. The final focused
load-tool run passed **41 tests**; the final focused suite passes **43** after the
schema/completion regressions. The first seed-distribution and report-finalization
regression failures are retained beside the successful runs. T143 remains unchecked;
the reference environment, scaled/cold/loss profiles and coordinator/authorization
cost attribution remain pending. No release profile is published.

The final `make check`, after the two post-run fixes, passed **382 Rust and 2110
Python tests**, with 73 external Python cases deselected
(`artifacts/t143-baseline-full-check-final.log`). Formatting, lint and type checks passed.

`artifacts/acceptance/t143-baseline-local.json` binds the failed local run, archived
measurement sources and separate read-only audit. The performance gate retains all
five reference cases as unrun; its previous version is preserved in
`performance-before-t143-baseline.json`. The refreshed
`artifacts/acceptance/readiness-t143-baseline.json` reverified ten historical gates and
retained five unrun gates with `complete: false`. The complete-release CLI exited 1
and retained `artifacts/t143-baseline-incomplete-check.json`. No supported profile
or final release report was written.

## T143 local transfer diagnostic; full performance gate remains open

The fresh native 10 GiB scenario passed in
`artifacts/t143-native-transfer-first/evidence/transfer-attempt-1/case.json`.
It rejected a partial chunk, retained 16 receipts across API restart without resending
accepted chunks, published all 1280 chunks, cancelled another transfer without publication,
and verified matching full public/native AFS checksums. Physical handback completed
Java 1 → OpenMIS 2 → Java 3 with unchanged native database schemas. The actual AFS
JVM resource flags, source stability, optimized worker and input hashes are retained.

The new transfer observer waits for actual server samples after the measured activity
and preserves both process lifetimes. Per-stream application-payload bounds were
**745472 bytes upload and 1114112 bytes download**, below 16 MiB, with 56273 upload
frame observations and 174080 download-allocation samples. Whole-process memory is
separate: aggregate service/dispatcher RSS peaked at 598360064 bytes. The second
principal completed 1826 searches; 14 observations fell in the forced service restart.
All stable resumed-upload/download searches succeeded; all-attempt p95 was 62.81 ms.

`artifacts/acceptance/t143-transfer-local.json` binds the actual evidence; the prior
performance receipt is retained as `performance-before-t143-transfer.json`.
The current performance gate records the local transfer as passed while retaining
`state: unrun`, `reference_environment.verified: false` and all five full profiles
unrun. [Performance results](../../docs/performance.md) give the timings and limits.
No reference constraints or cold-cache condition are inferred from this local run.

Validation: `artifacts/t143-full-check-first.log` passed **382 Rust and 2099 Python
tests**, with 73 external Python cases deselected. The final focused run passed
17 tests, including two capture-timing/stall checks added after that full run began.
The initial direct Python invocation failed in 68 SDK-example setups because it used
the read-only global Rust installation; the successful full check used the documented
workspace toolchain. Both logs are retained. The optimized build and new measurement
regressions passed. T143 remains unchecked pending full profiles, reference conditions
and coordinator/authorization cost attribution.

`artifacts/acceptance/readiness-t143-transfer.json` reverified ten historical gates
and retained five unrun gates with `complete: false`. The actual complete-release
CLI request exited 1 (`artifacts/t143-incomplete-check.json` and matching log).
The passing local transfer does not promote the overall performance or release gate.

## T142 complete: native workload generation and measurements

The `xtask load` command implements the exact canonical baseline/scaled plans,
including record/session populations, traffic mix, warmup/measurement durations
and halfway API loss. The executor uses the public Python SDK, preserves every
offered arrival/error/retry and durably retains original mutation keys/bodies/revisions.
It reserves uncertain targets and verifies completed receipts against canonical records,
independent native history increments and one durable job per acknowledged key.

Actual resource observations include SQLx pool occupancy, queue depth/age, PostgreSQL
activity/prepared work, process CPU/RSS/PSS/I/O, database descendants and host storage/
network counters. Upload tracking covers producer/queue/consumer capacities; download
tracking includes actual allocated capacities. The conservative per-stream application
payload bound is distinct from transport/allocator/kernel buffering and process RSS.
No observed transfer payload means no transfer-memory qualification.

`artifacts/t142-full-check-third.log` passed **381 Rust and 2,081 Python tests**, with
73 external Python cases deselected. The load subset has 34 passing tests, including
a real SDK header/exact-retry regression. Earlier full-check attempts and their Cargo
unit-test discovery fix remain retained.

The native smoke in `artifacts/t142-native-smoke-third/attempt-1/smoke.json` passed
its integration integrity checks: 64 independently Java-seeded records, four sessions,
one API and two workers, 80 offered interactions over 20 seconds, 11 completed and
acknowledged edits, 11 exact native history effects, zero lost/duplicate acknowledged
effects, canonical and Java readback, no prepared transactions, unchanged native schemas,
normal Java handback and stable measurement sources. Five resource samples had no errors.
The frozen worker and its build-input receipt are in `artifacts/t142-runner-bin/`.

The smoke's **separate workload target state is failed**: 13 busy-session arrivals,
21 retried HTTP 503 responses, and fewer than 95% successful within target in each
latency-gated class. Full repository checks ran concurrently on the shared local host.
This reduced fixture uses private sockets and unconstrained processes; it is not the
reference environment or either full profile. [Performance results](../../docs/performance.md)
and `artifacts/acceptance/performance.json` retain these observations and keep T143
unrun. Full warm/cold/loss profiles and cost attribution remain pending. The subsequent
local 10 GiB transfer result is recorded above.

Earlier smoke attempts are preserved. The first seeded/read back 64 records but failed
before measurement because Podman top requires cgroups; owned PID-namespace discovery
fixed it and actual PostgreSQL parent/descendant probes passed. The second measured no
mutations because SDK If-Match values were unquoted. The new real SDK regression reproduces
the rejection and verifies the corrected header and identical retry. Both attempts
returned cleanly to Java. No failed receipt was replaced or promoted.

## T144 rehearsal and evaluation materials

[The protocol](../../docs/usability/protocol.md) links four separate task cards
and the blank observation template. The scorer now uses the measured monotonic
interval for the 60- and 300-second limits. Rounding the displayed duration
cannot turn an overrun into a pass.

On 2026-12-31, `tools/usability_rehearsal.py` completed a synthetic Chromium
run on a fresh isolated fixture using the frozen `c742fe1` worker. The
[private rehearsal manifest](../../artifacts/t144-card-second/attempt-1/seed-manifest.json)
records 36 dated lookup specimens, a linking target, the saved researcher record,
two operation receipts and a registered dataset. A workspace USER found the
reference, saved and linked the record, located the intended specimen and opened
the dataset. Java verified 38 objects after normal handback. DSS returned the
same 30 file bytes. A separate fixture administrator published both dependent
BAM nodes and downloaded a package matching the inactive draft. The native
metadata fingerprint and model revision were unchanged.

The rehearsal consumes its disposable workspace. The evaluation still needs a
frozen build, fresh equivalent seeds, a facilitator pilot and actual sessions
with ten representative researchers (at least eight new to OpenMIS) and a steward.
No participant observations, times or ratings have been recorded. T144 and the
dependent T145 gate remain open.

## T146 and T147 documentation

T146 is complete for documentation: [operations](../../docs/operations.md),
[compatibility](../../docs/compatibility.md) and [configuration](../../docs/configuration.md)
cover deployment scope, all 44 server settings and provider fields, credential boundaries,
ownership/fencing, prepared/file recovery, backup/restore consistency and Q01–Q08 limits.
The old operation-specific content is retained in `docs/operation-status.md`.
T147's [researcher guide](../../docs/user-guide.md) and
[metadata governance guide](../../docs/metadata-governance.md) document actual workflows,
process/node bindings, proposal export/review and approved activation, with catalog
preparation kept separate from steward work. Local documentation targets were checked.

These pages explicitly retain the ordinary executable's missing production mutation
assembly, unrun restoration drill and incomplete release qualification. They do not
claim writable production deployment or publish a supported profile.

## T148 complete: evidence aggregation and traceability

The new evidence registry covers all 98 normative requirements/contract cases and
15 required gates. The aggregator verifies retained hashes and underlying native cases,
explicitly handles historical formats and archive-relative assets, and checks all 384
operation/client combinations against actual SDK success and Problem calls. It reports
passed, failed and unrun separately and requires all gates for complete certification.

The T148 readiness pass verified the ten historical foundation/story/SDK/recovery
gates and left performance, usability, final accessibility, configuration and final
validation unrun. Ten focused aggregation tests and 15 Rust command tests pass. Final full checks
passed **382 Rust and 2,091 Python tests**, with 73 external Python cases deselected
(`artifacts/t148-full-check-second.log`). The final metadata/provenance addition also
passed Ruff and all ten focused tests. `git diff --check` and local documentation
links/settings coverage passed.

`artifacts/acceptance/readiness-t148-final.json` retains the 98 requirements and 384
operation/client outcomes with exact assembler hashes. The actual CLI exited 1 when
required to produce a complete release, retaining all five unrun gates; its verified
negative-case receipt is `artifacts/t148-incomplete-cli-final.json`. A readiness-mode
run separately exited successfully while still reporting `complete: false`.
Task-scoped tooling receipts are `artifacts/acceptance/t142.json` and `t148.json`.
No final release report or supported profile was published.

Remaining tasks are T143 (reference performance, full profiles and cost attribution),
T144 (seeded observed sessions), T145 (final accessibility after usability), T149
(final clean setup/production assembly/portability and client matrices), and T150
(final qualification). T143/T144 lack the external deployment/participants confirmed
by the user; their dependent release gates remain incomplete.
See [acceptance.md](../../docs/acceptance.md) for report semantics and required gate inputs.

## T141 combined US7 acceptance

Both registered native access cases passed in `artifacts/t141-access-native-third.log`:

- `artifacts/t141-access/evidence/automation-647334-1798654706282657606/case.json`
  compares all 17 public operations with independent native SQL, exact-key replay,
  native-supported attribution and Java read/edit after physical handback.
- `artifacts/t141-access/evidence/automation-647334-1798654489010288642/case.json`
  verifies two independently issued existing sessions on separate APIs through grants,
  memberships, disable/reenable and eight denied writes. Sessions never provision
  credentials or implicit grants.

All three native schemas remained unchanged, no prepared transactions remained, and
Java resumed at generation 62. Failed attempts are retained: the oracle originally
looked for a table constraint instead of the native authorization-role domain, and the
Java follow-up DTO originally used an incorrect group-ID field and lacked its modified
flag. T127's history assertion now follows the actual native schema: only group deletion
has a native event; registerer fields and durable operation principals cover the other
supported attribution.

`tests/contracts/operation-coverage.json` now records measured success/Problem call
indices for all 96 operations on all four clients. The maintained updater verifies
actual call outcomes and typed Problems. T139 complete conformance and T140 replica
recovery are retained with their exact checksums; current SDK sources were compared
byte for byte with the qualified archives, and the same drivers are used by T141.

Fresh Ubuntu 22.04 deb/AppImage packages are in `artifacts/t141-desktop-deb/` and
`artifacts/t141-desktop-appimage/`, using the unchanged `artifacts/t136-ui-seventh` UI.
The first AppImage attempt could not download the upstream runtime. The successful
retry supplies an explicit verified runtime extracted unchanged from the T123 package;
`artifacts/t141-appimage-runtime.json` binds its provenance and checksum. The maintained
builder accepts `--appimage-runtime` and records its SHA-256.

All 42 graphical cases passed: access administration, catalogs/processes and schema
review on all 14 required environments. The measured matrix is
`artifacts/t141-graphical-complete.json`; eight physically independent patched native
fixtures are recorded in `artifacts/t141-graphical-shard-{1..8}/` (shard 6 uses
`-6-second` after a retained failed physical-backup attempt). Each installation ran
one case at a time. Both deb and AppImage passed on Ubuntu 22.04/24.04 and Debian 12,
under X11 and Wayland; Chromium and Firefox passed the same workflows.

The original larger fixture exposed synchronous Playwright callback starvation: an
independent operation-list read could block delivery of an already accepted mutation
reply, before native dispatch began. The maintained helper now waits for the page's
receipt before that oracle read and before dispatch. The original larger-fixture
regression passed with the current helper in
`artifacts/t141-browser-receipt-regression-third.json`, including G06, G14, 87 graphical
actions and successful physical handback. Both ordering tests reproduce failure in
the earlier helper and pass with the fix. Frozen variants are retained; AST comparison
permits only those added waits and requires every existing workflow step and assertion
to remain unchanged. Failed browser attempts and their queued-job resolution/handback
evidence remain separate from passing cases.

Firefox's first access attempt used unreadable fonts in nonstandard test directories.
An isolated rendering probe confirmed missing glyphs. Declaring the existing font roots
through `XDG_DATA_DIRS` preserves its sandbox and fixes rendering; access administration
then passed. Launch inputs retain the font checksums and probe provenance. A desktop
schema-review attempt received a real `model_capacity` response and passed on retry.
Package verification checks the bytes actually inside each archive, including
bundler-patched ELF paths, and permits only Tauri's exact observed empty-feature addition
to its isolated Cargo manifest copy. All failed attempts remain inspectable.

Final `make check` passed 373 Rust and 2,047 Python tests, with 73 external Python cases
excluded (`artifacts/t141-full-check-seventh.log`). The graphical matrix collector and
`tools/collect_us7_evidence.py` passed, producing `artifacts/acceptance/us7.json` after
verifying every required input. `docs/us7-acceptance.md` documents the scope, commands,
source comparison and failed-case recovery. T141 is complete. Full compatibility,
production write deployment, performance and human acceptance remain later gates.

## T140 four-instance recovery

The registered `replica-recovery` suite passed against four independent API processes
with distinct endpoints and pools. Eight edits were acknowledged, two through each API.
After API 0 was killed with SIGKILL, three survivors polled and replayed the original
receipts. The last worker was suspended after its durable commit decision; advancing
only its lease deadline could not authorize unfenced recovery or change its ownership.
Physical retirement of the writer generation resolved that decision exactly once.
All eight edits matched Java readback, with one job and one native property-history
addition each, zero lost/duplicate acknowledged effects, 23 exact-key cross-instance
replays, and changed-intent rejection. All three native schemas and unrelated state
were preserved; no prepared transactions remained. Java resumed at generation 52.

Measured evidence is collected in `artifacts/acceptance/replicas.json`, including:

- `artifacts/t140-replicas/evidence/collaboration-560820-1798652788619685235/case.json`
- `artifacts/t140-native-replicas-first.log`
- `artifacts/t140-compose-parser/result.json`
- `artifacts/t140-compose-entrypoint-second/result.json`
- `artifacts/t140-full-check-second.log`

Full `make check` passed 372 Rust and 2,030 Python cases (73 external Python cases
excluded). The official Compose parser v2.18.0 validated the native-only, one-API and
four-API profiles and rejected a missing required image. A real network-disabled,
read-only container passed the new entrypoint's configuration check. This host's
single-ID rootless Podman uses UID 0/default-root tmpfs; Docker-style tmpfs ownership
options were parsed, not executed. The rejected first attempt is retained.

The Compose profiles explicitly expose the standard server's current read-only API and
projection worker; its mutation dispatcher remains idle. The native recovery fixture
uses implemented production HTTP/coordinator/adapter services with controlled issued
sessions and explicit operator fencing. No Compose deployment, host/network-partition
recovery, scaled performance or production write qualification is claimed. File crash
boundaries remain covered by their separate matrix. T141 and final gates remain open.

## T139 installed native SDK conformance

All 96 operations passed through installed Rust async/blocking and Python sync/async
clients, with every declared success status and at least one actual typed Problem per
operation. All four clients passed G01–G14, including source decisions, approved native
activation, incompatible-change rejection and an actual catalog-loader/API restart that
preserved published process revisions. Service coverage includes real isolated OIDC
exchange/rotation/logout, fresh read-only compatibility assessment, public handover and
all 17 access-administration routes. Native AS records, AFS trees, DSS bytes and complete
definitions matched. All three native schemas remained unchanged, physical handback
reached `legacy_active` at Java generation 49, and no prepared transactions remained.

The separate boundary run passed all 13 checks for every surface: installed packages,
checkout-hidden/read-only qualification, unrelated Unicode working directories,
independent endpoints, timeout without cancellation, same-key retry, pruned receipts,
unknown required variants, precise values, presence semantics, query-bound pagination
and streamed ranges. Native readback and handback also passed, at Java generation 47.
The two registered tests and full `make check` passed. The latter records 372 Rust and
2,030 Python tests, with 73 external Python cases deselected. The acceptance collector
validated both native reports and the exact installed driver/package identities:

- `artifacts/acceptance/sdk-parity.json`
- `artifacts/t139-services/evidence/automation-508894-1798650051585757289/case.json`
- `artifacts/t139-services/evidence/automation-492330-1798649655047381973/case.json`
- `artifacts/t139-native-conformance-second.log`
- `artifacts/t139-native-boundaries-fourth.log`
- `artifacts/t139-full-check-seventh.log`

Native testing found and fixed Python query-filter serialization: `filters` now uses
its OpenAPI JSON schema instead of a Python object string. Both sync/async regression
cases reproduced the bug before the fix. Fresh immutable packages passed 1,092 tests
on each Python 3.11–3.15 interpreter and 14/17 Rust tests; qualification is recorded in
`artifacts/acceptance/sdk-packages-t139.json`. Frozen inputs are
`artifacts/t139-driver-third/manifest.json` and
`artifacts/t139-prepared-filter-fix/settings.json`. The maintained preparation verifies
every installed Python package file against its wheel. `docs/sdk-conformance.md`
documents reproducible commands, case selection and evidence scope.

Failed attempts remain retained: the first combined run encountered an upstream send
error on an already-tested large proposal rejection; negative-response filling now
skips routes with an existing typed Problem. Boundary runs exposed a harness query-name
typo, protocol-fault path encoding, and the Python SDK defect. All returned the physical
fixture to Java. Historical partial and synthetic mapping reports remain separate;
they do not replace the two complete native passes. Controlled source decisions and
OIDC peers are not institutional approvals; archive is the observed native container
no-op; unknown variants use an explicit protocol fault. T140–T150 and production
qualification remain incomplete.

## T138 locally installed SDK packages

The Python wheel/source distribution and Rust client/contract archives build from their
package manifests without publishing. Rust contract schemas are now embedded inside the
contract package; the generator's stale check verifies exact authoritative bytes. An
actual pre-fix Cargo package verification failed on checkout-relative schema paths;
the corrected contract archive verifies successfully. The client archive is assembled
without registry resolution of its unpublished contract dependency, then compiled and
tested through both extracted archives in an independent consumer with an explicit local
patch and retained consumer lockfile. Package/contract versions and archive hashes are
recorded in `artifacts/acceptance/sdk-packages.json`.

Installed wheel checks passed 1,090 cases each on CPython 3.11.13, 3.12.6, 3.13.18,
3.14.7 and 3.15.2. The extracted Rust packages passed 14 default-feature async cases
and 17 async/blocking cases with Rust 1.101.0. Linux mount namespaces hide the checkout,
mount packages read-only, disable external networking and run from a different directory
with spaces/Unicode. Python verifies its actual distribution/import location, typing
marker, all 96 methods per surface and embedded schemas. The scope is Linux x86-64 glibc;
other platforms, future Python releases and free-threaded builds remain unqualified.

The reproducible build/qualification commands and local dependency setup are documented
in `docs/sdk-packages.md`. Failed harness attempts remain preserved: a missing mountpoint
beneath a read-only root and a hidden interpreter symlink were corrected before the final
complete matrix. The first full repository check requested review-ledger entries for the
owned namespace paths; those entries now explain their explicit host bindings. Final
`make check` passed 372 Rust and 2,028 Python tests (73 external Python cases
deselected). Native all-operation parity and the full US7 matrix remain T139–T141.

## T137 SDK references and executable workflows

Versioned Python/Rust references enumerate all 96 operations on both client surfaces,
using actual typed signatures, manifest versions and the exact OpenAPI digest. The
reference generator's stale check is part of `make check`. The executable examples
cover catalog discovery, approved model preview/application, process drafts/publication,
source review creation/export/checks, file listing/download/upload, scoped administration,
handover and durable polling. Configuration, stable mutation keys and reviewed revisions
are explicit. Examples never require a database or invent review/handover approval.

All 16 command branches and denied requests passed through a local HTTP peer on Python
sync/async and Rust blocking/async: 68 cases, including exact request bodies, conditional
headers, streamed bytes, pending receipts and unrelated working directories with spaces
and Unicode. Both Rust modes compile; Python examples pass strict mypy. Six documented
request JSON blocks validate against the public schema. Full `make check` passed
372 Rust and 2,028 Python tests (73 external Python cases deselected). Source hashes
and logs are recorded in `artifacts/acceptance/sdk-examples.json`. This verifies examples
and references; installed-package qualification and native parity remain T138–T141.

## T136 graphical access administration

The shared administration page now covers identity, group, membership, role and scoped
grant workflows through all 17 public routes. Revision-bound edits, explicit deletion
confirmation, stable-key mutation receipts and current permission checks are shared
between browser and packaged desktop. Native legacy email values remain unchanged
unless edited. Permission loss clears cached entries, selected membership groups and
outstanding reads; subsequent refreshes cannot reveal the discarded choices.

Actual graphical runs passed in Chromium and the Ubuntu 24.04 X11 desktop using an
Ubuntu 22.04 baseline-built deb and identical shared UI sources. Every operation was
observed with a successful public response and canonical readback. The scenarios cover
keyboard input, retained invalid input, 200% zoom, scoped grants, observer denial,
revocation with repeated refresh, published completion and all four deletions. The
physical fixture was handed back to Java after each run. Evidence and source hashes
are recorded in `artifacts/acceptance/access-ui.json`.

Earlier runs exposed two additional defects now covered by regressions: destination
pickers treated a rebuilding index as an empty result, and delete receipt matching
expected plural target kinds instead of the native adapter's singular kinds. The
required full check passed 372 Rust and 1,960 Python tests, with 73 external Python
cases deselected; final WASM Clippy also passed. This evidence uses controlled issued
authentication sessions, a shared kernel and software graphics. It does not replace
T141's complete US7 SDK/native/client matrix or provider authentication acceptance.

## T135 public administration routes

All 17 identity/group/membership/role/grant routes are connected to bounded canonical
readers and the durable access worker. Every read uses the access publication barrier;
continuations bind actor, query and revision. Mutations require the appropriate current
native authority, stable idempotency keys and strong revisions for updates/deletions.
Queued and published receipts preserve their actual authorization scope, so revoked
callers cannot replay a previously accepted privileged operation to recover its result.
The fixture service and fenced worker accept the same explicitly selected authentication
configuration before advertising these operations.

The native HTTP suite exercises every route, conditional conflicts, duplicate replay,
no implicit grants, activation/deactivation, group-derived access, scoped administration,
and denied replay after revocation. `artifacts/t135-access-http-native-final.log` passes
and verifies native schema preservation. Controlled issued test sessions are used;
this is not identity-provider authentication acceptance. Role definitions expose only
the roles assignable by the native schema.

The native built-in system identity stores an empty email. Identity response contracts
now preserve native email text, including historical non-address values. Create/update
request contracts retain email validation. Four shared wire cases cover the distinction.
The full required check passes in `artifacts/t135-full-check-final.log`. The earlier
full-check log encountered the deliberately failing T136 model tests while they were
being introduced; the final run includes their implemented behavior. T136 graphical
work and the full US7 native handback/SDK/client matrix remain separate gates.

## T134 native administration writer and worker

The ten access mutations now use locked canonical native state, precondition checks,
read-only identifier planning, durable coordinator intent, prepared transactions,
commit verification and publication. Identity creation requires an exact external
subject binding from the operator's authentication configuration and creates no grant.
It does not provision an authentication credential or modify provider configuration.
Native instance administration governs group/membership and identity changes; instance
ETL can create identities. Grants require administration of their actual native scope.
An authorized self-revocation is preserved, while an unexpected permission change or
expired actor before prepare rejects the write. Active sessions reload canonical roles.

Group deletion writes the native authorization-group deletion event with its actor.
The native schema supplies no equivalent history rows for the other access changes;
their OpenMIS operation receipts remain separate. Existing native profile metadata,
registration attribution and unrelated fields are retained. The Java DTO's DISABLED
role is excluded by the native schema and is rejected before identifier allocation.

The original retained Podman runtime remains untouched. A new rootless runtime with
an explicit private XDG runtime directory successfully runs the same digest-pinned
images. A fresh seeded reference and physical-copy AS/DSS/AFS fixture were prepared;
the existing verified null-array-history patch was installed with schema/history/byte
preservation checks. Native Java observations cover provisioning, profile/group
changes, membership, grants, deletions and scoped permission limits. Evidence is in
`artifacts/t134-runtime-probe/`; these observations precede any US7 handback claim.

`artifacts/t134-access-native-final.log` passes the coordinator adapter test against
isolated native database copies, including scoped grants, self-revocation, denied
escalation, stale revisions, rolled-back plans, unexpected permission changes,
disabled-role rejection without sequence consumption and no stranded prepares.
`artifacts/t134-access-dispatch.log` passes the production worker integration suite,
including all ten access mutations, typed receipts and same-key replay. Native schema
checks pass. An earlier concurrent fixture invocation failed with Busy; the suites
were rerun separately, retaining the original failure log.

Full `make check` passed **365 Rust and 1,952 Python tests**, with 73 external Python
cases deselected (`artifacts/t134-full-check.log`). The subsequent disabled-role guard
passed the native regression. These are worker/adapter checks. The 17 HTTP routes,
administration UI, all-SDK native conformance and complete handback remain T135–T141.

## T132/T133 bounded convenience and transfer helpers

Both Rust surfaces and Python sync/async provide typed filter composition, bounded
page iteration and explicit operation waiting. Cursor loops, changed index generations,
invalid page sizes and exhausted page budgets fail. Waiting preserves pruned result
identities, structured failures and cancellation status without implicit mutation or
cancellation. The blocking Rust implementation uses the same async operation logic.

All four clients now support multi-file upload and resume with caller-supplied mutation
keys, verified server chunk mappings, per-chunk and complete-file SHA-256 checks,
empty-file checksums and durable publication identities. Received chunks are skipped
only after matching local bytes. Changed bytes, unexpected receipts, malformed manifests,
expired/cancelled/failed or already-publishing transfers fail explicitly. Empty manifests
are rejected before network IO. Resume metadata has an explicit configurable bound;
file payload buffering is bounded by the protocol chunk size, with multiple bounded
allocations possible. This is not a measured total process-memory or 10 GiB SDK claim.

The local Rust suite passes 17 tests, including async resume and actual blocking upload
through a local HTTP peer (`artifacts/t133-rust-second.log`). Python helper/transfer
suites pass 7/10 tests, including fresh upload, corrupted resume data, exact empty-file
hashes, range truncation and published identity. Full `make check` passed **362 Rust
and 1,952 Python tests**, with 73 external Python cases deselected by the normal unit
selector (`artifacts/t133-full-check-second.log`). Formatting, architecture/contracts,
Clippy and strict mypy also passed. The first full run caught missing constant-review
entries for packaged schema identifiers; exact-file rationales were added to
`docs/constant-reviews.json`. Existing native/graphical acceptance is still historical;
US7 acceptance has not run.

## T126–T131 SDK contracts and low-level clients

T126/T127 define catalog-driven SDK tests and external native/graphical access
acceptance gates. Their initial failing runs are retained in
`artifacts/t126-python-red-final.log`, `artifacts/t126-rust-red-unlocked.log`,
`artifacts/t126-sdk-parity-red.log` and `artifacts/t126-t127-native-red.log`.
The SDK-parity scenario remains unimplemented until T139; these test definitions
are not passing native acceptance. The administration UI invocation failed in
reference verification: the project-local Podman runtime cannot find its retained
pause process. An escalated retry failed identically, before administration
behavior could be exercised (`artifacts/t127-ui-escalated-red.log`). The retained
runtime was not reset. No US7 acceptance claim is made.

T128/T129 implement all 96 async and opt-in blocking Rust methods, sharing pooled
HTTP, typed errors, version negotiation, explicit configuration and bounded
same-request retries. The blocking runtime is owned and retained by download
readers. Blocking calls reject entered Tokio runtime threads. The local HTTP-peer
suite passes 13 tests, including all method references, all Problem statuses,
lost/truncated replies, independent configurations, timeout behavior, pruned
results, login continuation, invalid upload/range declarations and reader lifetime
(`artifacts/t131-rust-regression.log`). Clippy passed before the subsequent helper
work (`artifacts/t129-clippy-final.log`).

T130/T131 provide generated Python dataclasses, exact values/omission sentinels,
packaged offline schemas, all 96 sync and async methods, pooled HTTPX connections,
explicit transport injection, session negotiation and bounded retry behavior.
The 457-case model suite and 612 SDK signature/transport tests pass together
(`artifacts/t131-python-second.log`: 1,069 tests). Strict mypy passes
(`artifacts/t131-mypy-final.log`). Tests cover every declared Problem status,
response-body failures, version renegotiation, retry identity, Unicode paths,
secret-safe configuration errors and separate clients. The model corpus includes
every named API/bundle schema. A continuing login challenge remains a challenge.

The new generators and dependency rationale are documented in
[SDK development](../../docs/sdk-development.md). These are local transport/model
checks; native catalog-wide success/negative cases, installed package/platform
qualification and administration acceptance remain T138–T141. The earlier full
`make check` log below predates these SDK changes; current full verification will
be recorded separately.

## T125 completed browser and packaged desktop matrix

The retained passing suites cover Chromium, Firefox, and all 12 combinations of
Ubuntu 22.04/24.04 or Debian 12, X11/Wayland, and Debian/AppImage packages. The
[US6 receipt](../../artifacts/acceptance/us6.json) contains 108 measured cases:
94 qualified workflow cases and 14 administration-unavailable checks explicitly
deferred to US7. G01–G14, record collaboration, keyboard/200% zoom, session expiry,
revocation and version rejection pass. Every desktop combination also passes
relocation and an actual interrupted/resumed 10 GiB upload/download with matching
SHA-256, native dialogs, cancellation and expiry checks.

Collection revalidated every selected suite/case hash, archived scenario source,
evidence file, pinned environment, effective native patch identity, package bytes,
actual packaged executable, shared UI and successful Java handback. All selected
runs used the same service executable and UI. Three repeated suites use a newer
`ui_webdriver.py` differing only in safe error-code validation/reporting; the exact
reviewed diff is retained in the receipt. Workflow definitions and assertions are
identical, and sources remained stable throughout each run. Failed and superseded
attempts are retained. The receipt aggregates existing measured runs; collection
did not rerun graphical scenarios.

The collector is retained as `artifacts/t125-collect.py`. A fresh full `make check`
passed 345 Rust and 866 Python tests; 73 external Python cases were deselected by
the default unit-test command. The log is `artifacts/t125-acceptance-check.log`.
The collector initially compared packaged executable hashes with the builder's
pre-packaging binary; it now extracts and hashes the actual Debian/SquashFS
executable, preserving both identities rather than equating them.

Qualification uses distribution mount namespaces sharing Linux 6.8.0-151-generic,
Mesa software rendering and Weston on X11. It does not qualify separate kernels
or hardware graphics. Fixture-issued sessions and controlled review authorities
do not certify production providers or actual maintainer approvals. The measured
8 MiB native payload allocation excludes HTTP/allocator/kernel overhead; T143
retains process-memory/load qualification. SDK/admin parity, representative-user
evaluations and final native compatibility remain later tasks.

## T125 historical matrix development

The full declared browser/distribution/display/package matrix is in progress.
Individual T123 development cases use different UI revisions and do not form a
complete parity qualification. Fresh Ubuntu 24.04 and Debian 12 images were pulled
with the existing container signature policy and recorded by content identity in
`artifacts/t125-environment-inputs/images.json`; these are inputs, not qualified
environments. Ubuntu 22.04 remains the package build baseline. Environment
provisioning is in progress; no US6 acceptance report has been issued.

The first current-build Chromium suite passed catalog/processes, source review,
record collaboration and keyboard/zoom. Its session observations also passed,
but physical handback failed closed, so the suite remains failed. Retrying the
same blocked handover with unchanged worker inputs succeeded and returned the
original graphical fixture to Java generation 96. Both reports are retained:
`artifacts/t125-chromium-core-first.log` and
`artifacts/t125-session-handover-retry-first/activation.json`.
Investigation exposed a separate reproducible listing/inspection race when an
unrelated container is removed. Fencing now permits only independently confirmed
absence of that immutable identity; an existing or unobservable container still
blocks, and other overlapping writers are still detected. The three regression
checks have retained red/green logs under `artifacts/t125-container-disappearance-*`.

The single-ID container environment could not configure normal system package
ownership. Official checksum-verified cloud images were therefore provisioned in
local QEMU guests with the pinned GTK/WebKit versions, Secret Service, displays
and Unicode fonts. Their configured distribution filesystems are exported for
application mount-namespace runs; package inventories and empty `dpkg --audit`
results are retained under `.cache/t125-vm/`. These tests share the actual host
kernel and do not qualify separate guest kernels or hardware. Debian's native
input diagnostics passed for both Debian/AppImage packages on X11 and Wayland.
These are startup/input diagnostics, not completed workflow matrix entries.
The checker verifies exact mapped library hashes across the namespace boundary;
its six focused tests pass. Current full-suite attempts use immutable service
worker `170707fbcc9e1c5358fc7bf3535e214ed404ff313f687a7318d3053ee583cd21`,
which is also bound into each report's build identity. Three independent native
fixtures permit distribution runs without sharing database or storage state.

Startup/Unicode-input diagnostics now pass in all 12 declared distribution,
display and package combinations. Full workflow suites are running separately;
no matrix pass is inferred from those diagnostics. The configured rootfs receipts
are indexed in `artifacts/t125-environment-inputs/configured-rootfs.json`.
`make check` passes 345 Rust and 858 Python tests (73 external cases deselected),
including the new disappearance and namespace-library regressions; its complete
log is `artifacts/t125-full-check-second.log`. The earlier check failed Clippy on
unnecessary clones in the new test code; those were replaced with borrowed slices.

The complete current Chromium suite passed as `t125-chromium-core-second`;
its administration case explicitly checks the unavailable page and remains deferred
to US7. Firefox is running separately. The first Ubuntu 22.04 suite could not
display the large BAM catalog and remains failed. Two separate diagnostics retained
the unchanged inputs: the complete native response arrived in 2.54 seconds, and
the actual catalog page subsequently displayed in 4.88 seconds. These do not
explain the original timeout or replace full workflow qualification. The fresh
Ubuntu 22.04 suite has completed catalog/processes, including a real submission
after source withdrawal. Debian's first suite reached relocation but timed out
capturing the sign-in screenshot; its earlier workflow passes do not qualify that
environment as a whole. Snapshot diagnostics are in progress. Ubuntu 24.04 passed
relocation and reached its real 10 GiB transfer case. Failed attempts and their
normal Java handbacks remain retained alongside subsequent evidence.

Debian's screenshot stall reproduced with GLX disabled, including after explicitly
focusing the native window. Enabling GLX with Mesa software rendering passed 40
snapshots over four launches and the actual relocation case
`t125-bookworm-relocation-glx-first`. This is a display-fixture correction, not a
hardware graphics qualification. A further relocation regression preserved the
explicit host-library probe instead of overwriting it with the AppImage driver
prefix; its two tests retain red/green evidence. Wayland display settings now
provide a writable temporary mount for relocated application directories.
Corrected snapshot diagnostics verify both native package formats' actual runtimes.

Fresh `*-final-first` suites use unchanged scenario sources and independent
fixtures for all 12 native environments. Earlier suites are retained as development
evidence; some completed workflows were excluded because the runner source changed
during their execution. One earlier Debian source-review attempt also stalled
loading proposal choices after receiving a complete successful response; it remains
failed and is not explained by the screenshot fix. All 12 final native catalog/
process cases have passed, including submission after source withdrawal; the
remaining workflows are still in progress. Native fixture preparation retained
failed attempts for overlong container/socket names and one interrupted physical
basebackup. Fresh explicit names/paths and a separate successful backup resolved
those setup failures without altering the pristine reference. The current full
check passes 345 Rust and 860 Python tests, with 73 external cases deselected
(`artifacts/t125-full-check-final-first.log`). No US6 acceptance is issued yet.

Both final browser suites and five X11 desktop suites have passed. The Debian
X11 Debian-package suite failed during download observation with a WebDriver
error; its preceding cases and normal Java handback remain retained. All six
initial Wayland suites failed keyboard focus because headless Weston supplied no
keyboard seat. The corrected display fixture runs Weston with a real input seat
on an owned private X server; the application itself still connects through
Wayland with `DISPLAY` absent. Six focus diagnostics and actual process-environment
observations verify that distinction. Corrected Wayland suites use `*-final-second`.
The Ubuntu 24.04 Debian-package run failed during relocation navigation; its
underlying driver error is under investigation.

The Debian Wayland Debian-package review failure has a separate diagnostic:
`artifacts/t125-bookworm-large-response-diagnostic-first/page-13.json` records a
WebAssembly `RuntimeError` in Rust deallocation during typed proposal decoding.
The original successful IPC response, JSON serialization and UTF-8 encoding all
completed before the error. A subsequent instrumented full review passed, so the
cause remains unresolved; neither diagnostic qualifies the environment. Repeated
loads of an actual BAM-based proposal are being investigated with the unchanged
package. T125 remains open, and no US6 acceptance report has been generated.

Eleven selected complete suites now pass: Chromium, Firefox, five X11 desktop
configurations, and four Wayland configurations. The remaining failed suites are
Debian 12 X11/Deb, Debian 12 Wayland/Deb and Ubuntu 24.04 Wayland/Deb. Follow-up
diagnostics were interrupted before normal completion; their partial observations
(including 40 successful large-proposal renders) do not replace qualification.
`artifacts/t125-runtime-recovery-first/interrupted-diagnostics.json` records their
scope and retained logs. The private container runtime had lost its pause process
and retained stale container states. Recovery recreated only the four interrupted
fixtures' database containers from their recorded commands with existing data
mounts, and uses the production fencing controller for handback. No control rows,
fencing requirements or acceptance results were bypassed or reset. Further
diagnostics use fresh evidence directories; T125 remains incomplete.

Three interrupted fixtures completed controller handback after runtime recovery.
The fourth retained an unfinished upload: explicit fixture expiry at its recorded
deadline, verified retirement and `recover_retired` ownership reclaimed its
unclaimed staging. Its Java restart is disposable fixture setup; the old control
database remains blocked, as documented in `docs/recovery-fixtures.md`. Recovery
receipts are under `artifacts/t125-runtime-recovery-first/`. A fresh Ubuntu 24.04
diagnostic passed 100 workspace switches, and a fresh Debian 12 diagnostic passed
40 large proposal-list loads, both with subsequent Java handback. These results
do not establish the causes of the earlier intermittent failures. Full-review
and transfer diagnostics are continuing; no additional task is marked complete.

The resumed T125 investigation retained another instrumented failure:
`artifacts/t125-bookworm-review-stress-first/3/page-6.json` records an
out-of-bounds WebAssembly memory access during contract-validator construction
while checking a small quality-model proposal. Thus a large response alone does
not explain the failures. Three preceding instrumented reviews passed; four
subsequent full reviews with only error listeners also passed and completed Java
handback (`artifacts/t125-bookworm-review-errors-only-first/`). The real 10 GiB
transfer diagnostic completed with matching source/download checksums and Java
handback (`artifacts/t125-bookworm-x11-transfer-driver-diagnostic-second/`).
None of these results establishes the original failures' causes.

The WebDriver reporter now preserves the standard `unknown error`, `script timeout`
and `no such window` codes while still excluding remote messages and form values.
Malformed non-string codes also produce a sanitized driver failure instead of
crashing the reporter. Regression evidence is in
`artifacts/t125-driver-errors-{red,green}.log` (five reproduced failures, then
16 affected tests passing). Required checks pass with 345 Rust and 866 Python tests,
73 external Python cases deselected
(`artifacts/t125-driver-errors-full-check-second.log`). The first full-check attempt
omitted the documented desktop dependency environment and failed during dependency
discovery; that log is retained separately.

A standalone harness of the unchanged contracts crate passed 30 default WebKitGTK
runs and five runs with earlier JIT optimization, each checking the existing wire
cases and complete BAM bundle six times. Dependency versions match the workspace;
this harness does not exercise the full UI or native bridge and does not qualify
either. Artifacts are under `artifacts/t125-contract-wasm-diagnostic/`. Full UI
read-response replay diagnostics are separate from live-service acceptance.
Fresh complete suites for the three affected desktop environments now use the
improved reporter. Earlier selected suites retain their original scenario-source
identity; they are not silently relabeled as runs of the revised tooling. T125
remains open and US6 acceptance has not been issued.

## T124 desktop guide

`docs/desktop.md` documents development-package installation, workspace connection,
credential handling, supported-target qualification limits, transfer and status
recovery, explicit preference/cache overrides, and execution outside the checkout.
Commands and labels were checked against the implemented launcher, CLI and UI;
relative links resolve. The README links this guide and reports the current
implementation scope without claiming full compatibility.

## T123 graphical runner

The runner now drives shared workflow definitions with actual Chromium/Firefox or
the extracted Debian application through WebKitGTK WebDriver. It verifies pinned
engine/runtime inputs and identical UI assets, uses private display authorization
and Secret Service, forwards original responses from a separate native fixture,
and retains completed actions, screenshots, public readbacks and failure evidence.
See `docs/graphical-tests.md` for explicit settings and current limitations.

The catalog/process case passed in Chromium and the packaged Ubuntu 24.04/X11
client on the T121 UI bundle. It performs real process composition/publication,
checks pending-schema rejection and immutable pins after a distribution update,
then withdraws source approval and creates a real record through the already
published process. New activation remains blocked. These scoped reports are under
`artifacts/graphical acceptance t123 ü/evidence/`, named
`t123-catalog-browser-seventh` and `t123-catalog-desktop-second`.

Firefox exposed a production transport defect: the no-referrer policy combined
with same-origin fetch mode produced a null Origin on mutations. The browser
transport now uses CORS mode after explicit same-origin URL validation; it retains
same-origin credentials, forbidden redirects, the privacy policy and strict server
CSRF verification. The controlled regression fails on the previous build only in
Firefox and passes on the corrected build in both browsers. All 19 selected
browser/transport checks pass in `artifacts/t123-origin-green-first.log`. The real
native-backed Firefox case then passed as `t123-catalog-firefox-origin-second`.
The corrected Debian case also passed as `t123-catalog-desktop-origin-third`.
The corrected shared UI is `artifacts/t123 shared ui origin fix ü`; updated baseline
packages are being qualified separately from the historical T122 packages.

The initial full T123 checks passed 335 Rust and 850 Python tests, with 69 external
Python cases excluded (`artifacts/t123-full-check-first.log`). Checks after the
Firefox correction passed the same 335 Rust and 850 Python cases, with 71 external
Python cases excluded (`artifacts/t123-full-check-origin-second.log`). WASM
Clippy passed in `artifacts/t123-wasm-clippy-origin.log`. All ten source-review scenarios passed in Chromium in
`t123-review-browser-first` (84 actual UI actions). Native review remains under
validation. The first native attempt found a fixture namespace issue in the new
library probe; the corrected diagnostic now measures the running Debian process.
An AppImage diagnostic also passed with its matching 2.50.4 driver and bundled
GTK 3.24.33/WebKitGTK 2.50.4. Neither diagnostic is workflow qualification.
The Chromium record case passed as `t123-records-browser-second`, including
reconciliation, lost-response retry, native history, deletion and restoration.
The Chromium keyboard/zoom case also passed as `t123-keyboard-browser-second`,
including error focus, 200% layout, Unicode rendering, editing and reconciliation.
Its source-stability flag is false because unrelated runner sources changed
during this development run; it is not final parity qualification.
The native keyboard/zoom case passed as `t123-keyboard-desktop-second`, with
stable scenario sources. Its first run exposed WebDriver dropping literal
newlines; the runner now dispatches actual Return keys between lines. An actual
packaged WebKit input diagnostic confirmed exact multiline Unicode text before
the successful workflow rerun. Full-suite orchestration is now
implemented and rejects missing cases. The later native-transfer result below
completes that development case; the distribution/display matrix remains T125.
Neither US6 nor full compatibility is certified by these individual workflow results.

Native review exposed a product defect in metadata exports: browser blob
downloads were blocked by the desktop navigation policy. Proposal and activated
model exports now fetch validated, exact-content JSON through the native scoped
API and write through an approved GTK destination handle. Native regression tests
verify content identity, destination ownership and cleanup; all 19 selected
browser regressions also pass on the rebuilt UI. The baseline Debian/AppImage
packages are under `artifacts/t123-linux-packages-export/`. Actual GTK chooser
automation passed its standalone Unicode-path diagnostic; packaged exports remain
under validation. The new full check passed in
`artifacts/t123-full-check-export-first.log` (336 Rust and 852 Python tests, with
71 external Python cases excluded).

The live graphical run also exposed `/capabilities` always reporting search as
unavailable. The endpoint now reports the configured search service's actual
readiness. The native HTTP regression first failed on the old implementation,
then passed with unavailable, rebuilding, ready and invalidated generations
(`artifacts/t123-capabilities-search-{red,green}.log`). The next graphical run
uses the rebuilt, immutable worker rather than the earlier server executable.
The full check after this correction also passed the same 336 Rust and 852 Python
tests (`artifacts/t123-full-check-readiness-first.log`).

The packaged relocation case passed as `t123-relocation-desktop-second`, with
stable scenario sources. The actual application's namespace hides the source
checkout; its application mount is read-only, file hashes remain unchanged, and
both the package and working directory are outside the checkout in a path with
spaces and Unicode. The UI displays sign-in, saves/selects a fresh profile, then
opens the metadata catalog using an issued fixture session. This uses the local
Debian package/runtime overlay and does not qualify distribution installation or
an external identity-provider flow. Source-review development also verified the
actual proposal-package GTK export; its subsequent retries exposed and corrected
test-observer handling of retryable consistent-read conflicts and loading states
between source pages. The complete native review case then passed all ten G03–G11
and G14 scenarios as `t123-review-desktop-export-sixth` (96 UI actions), including
both GTK exports. Its scenario sources changed during this development run, so
the report does not qualify as final source-stable parity evidence. Later runner
reads wait for the displayed audit revision before fetching the full proposal,
avoiding unnecessary concurrent reads of large BAM candidates.

The session/version scenario passed in Chromium and the packaged Linux client
as `t123-sessions-browser-first` and `t123-sessions-desktop-first`. Native sources
were stable; the browser development run changed sources during execution. It waits for the
actual issued cookie/bearer session to expire, revokes through graphical sign-out,
and delays original authorized history responses to check that they cannot
restore restricted views. Its unsupported-version branch is explicitly a
negative protocol fault applied only to successful capabilities responses. The
report labels and hashes that injected response separately; it never counts as
positive native service evidence or alters authentication failures.
The associated helper tests and full check pass in
`artifacts/t123-full-check-sessions-first.log`: 336 Rust and 854 Python tests, with
71 external Python cases excluded. These scoped session checks do not qualify
the complete distribution/display matrix or external identity-provider flow.

The native transfer scenario is implemented; its real 10 GiB graphical
validation is still in progress. Native staging snapshots and download receipts
report measured owned payload Vec capacity without exposing file bytes or paths.
The download regression exposed geometric Vec growth beyond the eight-MiB
chunk bound (15,685,760 bytes for an 8,388,608-byte reply). The transport now
reserves the validated content length and caps capacity growth for replies
without that header. The four targeted native upload/download tests pass in
`artifacts/t123-native-transfer-metrics-green.log`; the red measurements are
retained in `artifacts/t123-native-transfer-metrics-first.log`. These capacity
measurements exclude allocator/HTTP/kernel overhead; T143 retains process-memory
qualification. The rebuilt Debian package is under
`artifacts/t123-linux-packages-transfer-metrics/` (Debian and AppImage).
The first native run exposed a WebDriver scrolling/layout race before any upload;
the runner now centers and observes an unobscured stable target before one actual
click. The second run opened and cancelled the real GTK chooser but correctly
failed because the observer could not attach to Tauri's immutable command
function. The observer now watches IPC fetch requests/replies without changing
them. Its controlled Chromium regression verifies response identity, cancellation,
measured status and rejection of unexpected payload fields; this is observer
validation, not native workflow acceptance. The third run confirmed directory
selection and cancelled-chooser observation, but the service rejected transfer
creation because the reused graphical fixture had a 32 MiB file limit. The
large-transfer settings now select 16 GiB per file and a bounded 128 GiB
preservation budget; the runner rejects undersized settings before creating a
case. The fourth native run verified cancellation of the chooser, actual directory
selection, changed-chunk rejection and resumption of the same upload. It was
intentionally interrupted before publication after inspection exposed a download
scaling defect: each eight-MiB request caused a fresh whole-file server hash.
It is failed development evidence, not transfer acceptance.
The updated full check passed 337 Rust and 854 Python tests, with 72 external
Python tests excluded (`artifacts/t123-full-check-transfer-metrics-second.log`).
The additional native HTTP regression rejects a chunked response without its
required Content-Length and verifies the destination remains empty before cleanup.

Native downloads now retain one authenticated response across bounded eight-MiB
writes. Pause closes the response and releases its request permit; resume opens a
range at the confirmed offset with If-Range. The server's full-content check is
unchanged. Tests cover a single request across progress steps, pause/resume,
truncation and retry, concurrent-step rejection, session invalidation, bounded
capacity and cleanup. The initial request-count regression failed on the old
implementation (`artifacts/t123-native-stream-red-real.log`). The corrected native
bridge suite passes all 40 tests (`artifacts/t123-native-stream-all-bridge-second.log`).
The shared UI and Ubuntu 22.04 baseline Debian/AppImage packages have been rebuilt
under `artifacts/t123-linux-packages-native-stream/`.
The final full check passed 342 Rust and 856 Python cases, with 72 external Python
cases excluded (`artifacts/t123-full-check-native-stream-final.log`). WASM Clippy
also passed. The streaming relay records a paused file response as incomplete;
its real socket-disconnect regression and the controlled IPC observer checks pass.
Fresh native candidate bindings reflect the updated dependency lock; their
acceptance map remains empty.
An isolated optimized hash-loop diagnostic processed the 10 GiB source in 7.46 s
(`artifacts/t123-range-hash-probe/release-result.json`); this is not HTTP or product
performance qualification. The fifth native graphical run used an optimized worker
and completed the actual 10 GiB upload, publication recovery, too-late cancellation,
and resumed native download. The output SHA-256 matched; the download used exactly
two HTTP requests and confirmed every eight-MiB write. The later small-file
cancellation branch failed because the test helper clicked GTK's Select button
before it became enabled. The failed case remains preserved as
`t123-transfers-desktop-fifth`; its normal handover restored Java generation 72.
These successful earlier stages do not make the entire case pass. The chooser
helper now waits for an enabled, sensitive native action and explicitly focuses
the location entry. Four actual GTK checks passed (two file selections, directory
selection and saving), including exact Unicode paths, in
`artifacts/t123-native-dialog-readiness.log`. The complete rerun passed with stable
sources as `t123-transfers-desktop-sixth`: actual 10 GiB staging and verified
resumption, checksum rejection, publication recovery, too-late cancellation,
exact two-request native download, pre-publication cancellation and expiry with
new selection. All 1,280 download progress offsets were observed; source and
output SHA-256 matched. The peak native payload Vec capacity was 8,388,608 bytes,
with zero file payload bytes crossing IPC. Normal handover restored Java generation
74. The capacity measurement still excludes transport/allocator/kernel overhead;
this is one actual local Debian/X11 workflow, not T125's full environment matrix
or T143's process-memory/performance qualification.

The first browser access scenario exposed a missing `/access` shell route. An
actual HTTP regression failed with 404, then passed after adding that route
(`artifacts/t123-access-route-{red,green}.log`). This only exposes the existing
unavailable-state page; administration remains deferred to US7. Both actual client
checks passed with stable sources as `t123-access-browser-second` and
`t123-access-desktop-first`. They verify the unavailable page and recovery
navigation, and explicitly do not claim administration acceptance.

The first native record workflow reached the actual search results but found
zero-height inline link boxes in the packaged WebKit runtime. The runner correctly
refused an obscured/empty click target; the failed case remains
`t123-records-desktop-first` and handed back to Java generation 80. A standalone
native probe reproduced the problem across paragraph, heading, list, definition
and table links. Links now have an explicit inline-block line box with bounded,
wrapping width. All five native pointer-navigation probes passed in
`artifacts/t123-native-link-probe-green-second.log`, and all four controlled browser
search/navigation tests passed in `artifacts/t123-link-areas-browser-tests.log`,
including the 200% layout check. Both baseline packages were rebuilt under
`artifacts/t123-linux-packages-link-areas/`, with identical shared UI assets.
The second actual record run reached all actions but a real 503 operation-status
read during restoration required the UI's explicit refresh control. Restoration
had committed; the UI correctly retained its unresolved state. The scenario now
uses that offered status action once after independently verifying completion,
without replaying a mutation. A controlled browser test verifies recovery from the
canonical 503 with one mutation and one effect
(`artifacts/t123-lifecycle-status-canonical-browser-test.log`); all four lifecycle
browser tests also passed. The complete native record case then passed with
stable sources as `t123-records-desktop-third`. The fresh native keyboard/200%
zoom case passed as `t123-keyboard-desktop-link-areas`, also with stable sources.
No workflow pass is inferred from the synthetic native probes. T123's runner and
registered scenarios are implemented and exercised; full matrix qualification
remains T125.

The interrupted upload correctly blocked Java activation after Rust retirement.
The standalone fence command could not resume after those containers were already
removed. The handover controller now offers `recover_retired`: it rechecks the
retained isolation inventory, current container absence, exclusive roots and all
SQL fences before granting a blocked recovery epoch. It cannot grant normal write
admission. Actual fixture verification rejected an unrelated worker inventory,
then advanced recovery from 66 to 67. Trusted maintenance expired one upload and
removed its 985 accepted chunks; no live transfers or operations remained. Java
fixture generation 68 was started using the existing disposable fixture setup
path, not as certified production activation. The original failed case and all
recovery receipts remain intact under `t123-transfers-desktop-fourth/`.

## T122 baseline Linux packages completed

The explicit `xtask desktop build` command builds `.deb` and AppImage on x86-64
Ubuntu 22.04, using pinned Tauri CLI 2.13.1 and the shared five-file UI bundle.
Runtime metadata and a relocatable launcher accompany both packages. Actual ELF
inspection measured GLIBC 2.34, within the declared 2.35 ceiling. Both actual
packages were extracted and their launchers passed `--runtime-check` from an
unrelated directory. Archive permission checks reject unreadable resources,
privileged bits and shared writable files. A pristine Ubuntu container confirmed
that absent GTK/WebKit libraries produce an actionable diagnostic and exit 78.

The packages and receipts are in `artifacts/t122-linux-packages/`. The scoped
selector `artifacts/t122-validation-final.json` binds those artifacts and the full
check: 334 Rust and 845 Python tests passed, with 67 external Python cases excluded.
The workflow builds both formats and retains failure logs without publishing a
release; it has not been run on remote CI. Build instructions are in
`docs/desktop-builds.md`.

The local baseline container has a single UID mapping. Build dependencies were
unpacked and used successfully, but dbus/fontconfig ownership post-installation
could not finish; the preparation log preserves that limitation. These builds do
not certify distribution installation, graphical workflows, real system-browser
sign-in, native dialogs, the display matrix or 10 GiB transfers. Those remain T125.

## T121 native selections and streaming completed

GTK native file/directory/save dialogs now return only opaque selections and safe
relative names. Native code retains descriptors, rejects special files/symlinks,
confines directory opens beneath the approved directory descriptor, and detects
changed content. A cancelled download removes only its owned, unchanged partial;
replaced or externally modified destinations are preserved and cleanup failure is
reported. New save destinations are required; existing files are not overwritten.
Navigation, logout and profile retirement stop local work and release selections.

Browser and native uploads now share one staging/resume/checksum algorithm in
`crates/ui/src/transfers/staging.rs`, using target-specific I/O adapters. Native file
reads, checksums and binary HTTP stay in Rust with an 8 MiB chunk ceiling. The webview
receives opaque selections and bounded progress snapshots, never file payloads.
Resumption verifies accepted chunk hashes and rejects changed selections. Completing
local staging returns publication checksums only; the existing shared UI still makes
an explicit durable publication request and displays its actual server outcome.

Native verified downloads retain the selected destination, source/version binding,
offset and running digest. The shared range validator checks lengths, Content-Range,
ETag and SHA-256 headers. Pausing resumes from the confirmed native offset; completion
requires the whole-file digest and a synchronized write. Downloads resume within the
current page; after reloading, select a new destination and restart, as the UI states.

Thirty-three native bridge tests and three preference tests passed, including actual
HTTP chunks larger than one 8 MiB boundary, resume, cancellation, incorrect digest,
profile retirement and destination preservation. Fifteen controlled shared-browser
foundation/transfer cases passed against `artifacts/t121 shared ui first ü`. The full
check passed with 333 Rust and 842 Python tests (67 external Python cases excluded).
`artifacts/t121-validation-final.json` binds the logs and five shared asset hashes.
These checks validate implementation boundaries and browser regression; native GTK
chooser interaction, 10 GiB network measurements, installed read-only relocation and
the distribution/display matrix still require the real packaged T125 acceptance run.

## T120 native sessions and instance isolation completed

Profiles now persist explicit server addresses and optional administrator-supplied
browser sign-in callback addresses. Editing or selecting a profile retires its old
client; instance locks prevent competing preference writers. Native requests enforce
profile origin, API routes and advertised operations, own authentication headers,
reject redirects and bound response sizes. Failed session rechecks clear credentials
and negotiated capabilities. No bearer token is returned to the webview or stored in
web storage. Lost logout replies leave the client locally signed out with an explicit
revocation warning.

The Linux Secret Service adapter uses an explicit backend and profile/instance keys.
Durable, non-secret revocation markers prevent an unavailable credential store from
restoring a locally revoked or superseded session after restart. Two actual private
GNOME Secret Service tests passed for persistence, rotation, deletion and unavailable
store recovery in `artifacts/t120 secret service fourth ü/tests.log`. The fixture
keeps the normal Unix D-Bus authentication and supplies a process-local NSS mapping
for the host's otherwise unmapped user; it changes no host account or home directory.

Browser SSO launches the system browser through GIO and receives the response on the
exact configured loopback IP/port/path. The server remains responsible for OIDC/PKCE
verification. Native HTTP tests cover callback binding, duplicate parameters, cancelling
or retiring a pending login, concurrent sign-in exclusion, and revocation when
cancellation races with completion. The native command surface exposes neither an
arbitrary browser opener nor an authorization-response completion command. An OIDC
provider must have the same exact callback registered on the server and identity
provider; the application does not guess an address or relax the redirect policy.

`artifacts/t120-validation-final.json` binds the validation logs and OS fixture build.
The full project check passed with 327 Rust and 842 Python tests (67 external Python
cases excluded); 27 native bridge and three preference tests passed. Native and WASM
Clippy passed. All four controlled browser foundation cases passed against
`artifacts/t120 shared ui first ü`, whose five asset hashes are recorded in
`artifacts/t120-ui-assets-first.json` and staged for the desktop shell. Callback and
controlled HTTP tests do not constitute a real browser/identity-provider or packaged
WebKitGTK matrix pass; that remains T125. Native dialogs and streaming are T121.

## T117–T119 desktop boundaries and packaged-resource shell completed

The native bridge test target now exercises profile/origin/path confinement,
header ownership, contract negotiation, credential redaction and instance isolation,
rotation/logout invalidation, and approved opaque file selections. It includes a
sparse 10 GiB file range test with an 8 MiB read ceiling; this is a local bounded-read
check, not the required 10 GiB network-transfer acceptance. Eighteen bridge tests
and two preference-isolation tests pass in `artifacts/t119-native-tests-fourth.log`.
The real Tauri ACL resolver, with its documented mock window runtime, rejects remote
origins, other windows and arbitrary shell/filesystem/credential commands. No
packaged graphical pass is inferred from this unit harness.

Eight desktop scenario tests are registered in `tests/ui/desktop.rs`. They require
actual browser and packaged WebKitGTK execution with matching shared assets and
scenario identities. Assertions cover the implemented governance paths, records,
collaboration, keyboard/zoom/Unicode, sessions, version rejection, relocation and
native transfers. Unimplemented US7 administration is explicitly deferred rather
than counted as qualified. Compilation passed in
`artifacts/t118-desktop-compile-first.log`; execution without explicit settings fails
as required in `artifacts/t118-desktop-prerequisite-second.log`. The earlier command
used an incomplete exact test name and ran zero tests; it is not acceptance evidence.
The packaged executor and full environment matrix remain T123/T125.

T119 is complete at shell scope. The shell embeds the same five Leptos assets, provides
profile selection and configuration, restricts navigation and IPC, and resolves
preferences/cache through platform APIs or explicit absolute CLI overrides.
The webview data directory is inside the selected instance cache; the mock startup
caught and removed a default-directory fallback on the read-only test host.
`artifacts/t119 shared ui third ü` is the current shared package and
`artifacts/t119-ui-assets-third.json` records its hashes. The first UI build required
a lockfile refresh; the second completed compilation but lacked the explicit local
wasm-bindgen executable. The third build passed with the documented local tool.
The full project check passed with 317 Rust tests and 842 Python tests (67 external
Python cases excluded), recorded in `artifacts/t119-full-check-first.log`. All four
controlled browser foundation cases passed against the new shared assets in
`artifacts/t119-browser-regression-first.log`; they retain their controlled API scope.
Native Clippy passed in `artifacts/t119-clippy-first.log`. Tauri-generated dependency
schemas are excluded from first-party constant review; the authored shell config and
capabilities remain checked. Test fixture endpoints and the official configuration
schema have explicit ledger entries. Actual read-only packaged relocation and graphical
matrix qualification remain the external T125 gate.

Native HTTP and Secret Service adapter foundations are present, but complete session
integration, native OIDC, real credential-store validation and streaming dialogs are
still T120/T121 work. No US6 acceptance report or desktop distribution is claimed.

## T115 public native recovery completed

All 25 configured native cases passed through the public mutation service. The six
Rust test groups cover nine record crash checkpoints, eleven file checkpoints, an
expired but live owner, two failed physical fences, partial-publication readers,
and lost-response/idempotency/replica/pruning behavior. Evidence and per-case build
identities are frozen in `artifacts/t115-validation-final.json`; the full native
run is `artifacts/t115-public-recovery-final-first.log` (six groups passed in
1624.26 seconds). The fixture ended with Java generation 99 as the sole writer,
with no unresolved native prepared transactions.

The dedicated collaboration copy, `artifacts/fixtures/collaboration native ü`, and
its independent control cluster preserve the pristine reference and older
acceptance fixtures. The verified null-array-history patch is installed. Explicit
private settings are `artifacts/collaboration acceptance t115 ü/settings-recovery.json`;
the executable was frozen at SHA256
`1d2f60a24a780b968a9bcd4d443531812daf559f2318db56496537f988da412e`.
The recovery suite loads the original synthetic forms/file catalogs; it does not
claim new BAM qualification.

Recovery uses the original retained decision only after verified physical exclusion
of the previous generation. Record and file operations select their corresponding
production verifier even when both services are enabled. Repeated recovery and
same-intent replay do not resubmit mutations or duplicate native history. A held
download retains its original file version while mixed publication reads are blocked.
Failed fencing leaves the decision and native work unchanged until the obstruction
is repaired. A live expired worker cannot gain a replacement through lease expiry
alone. Result pruning preserves replay identity while rechecking current access.
Independent Java reads and native attribution/history comparisons pass after handback.

The required project checks passed with 297 Rust and 833 Python tests (67 external
Python cases excluded; `artifacts/t115-full-check-first.log`). Earlier individual
probes and failure logs remain retained. T115 is complete; graphical/native
collaboration acceptance and subsequent legacy edits remain T116. US5 story acceptance is recorded below after the remaining collaboration cases passed.

## T116 collaboration and native browser acceptance completed

`artifacts/acceptance/us5.json` records all 34 required cases: four public native
collaboration cases, five native browser cases, and the 25 T115 recovery cases.
The immutable selection and 13 successful validation logs are bound by
`artifacts/t116-validation-final.json`. Each case identifies its actual executable,
scenario sources, packaged UI, native reference and exclusive writer transitions.
The story collector rejects missing cases, altered evidence, unresolved participants,
failed preservation and fabricated browser replies; its nine guard/scope tests pass.
The final dedicated fixture state is Java generation 129 with no unresolved participants.
This is scoped story acceptance; complete desktop/SDK parity and T150 compatibility
certification remain outstanding.

Two distinct principals/sessions open one revision, the winner commits, and the stale
writer fails without native effects. Canonical property, placement, relationship and
lifecycle drift is detected even when native timestamp/version values are unchanged.
A lost HTTP response replays one operation across pending/completed/replica/pruned
states, with one native effect and no duplicate history. Permission revocation after
admission is rechecked under lock and restricted records/receipts are not disclosed.
Temporary fixture grants are restored exactly. Native evidence is retained in
`artifacts/t116-stale-third.log` and `artifacts/t116-replay-revocation-first.log`.

Delete/restore rejects observer/protected deletion and stale restore, preserves
relationships and attributed history, and completes six exclusive family entries:
Rust deletion, Java trash observation, Rust restoration, Java readback and subsequent
edit, Rust public observation of that edit, and final Java handback.
`artifacts/t116-lifecycle-second.log` passes this complete round trip. Java 7.0.0
`getSamples` omits trashed samples; the test verifies that omission and actual
`searchDeletions` membership, then independently compares full fixture properties,
visible relationships and native intervals through SQL, explicitly labelled
`native-sql`. Restored/active records and history still require normal Java API
comparison. No product behavior or reference patch was changed to accommodate this
native API limitation.

The packaged shared browser UI passed all five cases against original service replies:

- `artifacts/t116-browser-retry-first.log`: retain input after a real lost reply,
  retry identical intent and show success only after one committed effect.
- `artifacts/t116-browser-reconciliation-first.log`: two independent browser
  principals, explicit keyboard choices, a fresh revision/key, and preservation
  of the first editor's note. The rendered result was visually reviewed.
- `artifacts/t116-browser-history-second.log`: every displayed page and refreshed
  page matches actual history, including attribution, times, precise large integers,
  native array NULLs and Java comparison after a subsequent edit.
- `artifacts/t116-browser-lifecycle-first.log`: explicit consequences/confirmation,
  truthful pending/completed states, protected-record denial and native handback.
- `artifacts/t116-browser-revocation-first.log`: denied access and actual logout
  discard drafts/history; delayed authorized replies cannot restore the restricted
  view, and browser local/session storage contains no drafts.

Required checks pass: 297 Rust tests and 842 Python tests, with 67 external Python
cases excluded (`artifacts/t116-full-check-second.log`), plus native Clippy and the
explicit native/browser runs above. The existing browser fixture still lacks CJK
font glyphs; Unicode preservation passes, while complete font coverage remains
client-environment qualification. Earlier failures are retained: missing runner
registration, a relationship-creation request incorrectly carrying If-Match, the
trash API omission, and a history assertion incorrectly expecting the newest value
on the first page. The corrected history driver traverses the native oldest-first
ordering. An initial compile command used the wrong test target name, and a direct
mypy invocation over untyped fixture scripts exceeded the configured typed-package
scope; the corrected targets and configured project type check pass.

The 2026-12-28 engineering amendment adds NFR-001–NFR-004, SC-017/SC-018 and Q01–Q08
for module boundaries, typed configuration and portable paths. Constitution v1.1.0 governs
these requirements. T013/T015/T017 establish their foundation; later tasks cover clients,
tools and full relocation evidence. The server example now uses configuration-file-relative paths; client/resource portability
remains part of the unfinished tasks.
No product configuration/architecture/relocation acceptance result is claimed by the
reference inspection tooling or earlier setup checks.

## Completed setup

- Nine-crate Rust workspace with Rust 1.101.0, native/WASM/desktop dependency builds,
  Cargo.lock and separate domain, contract, adapter, coordinator, server, client, UI,
  desktop and development-tool boundaries.
- uv workspace and lockfile, Python package scaffolds, and the original Spec Kit Git
  revision preserved in the local `.venv`.
- Formatting/lint/type/test commands, CI configuration, ignore files, an isolated
  reference deployment template, and documented local environment setup.
- Typed development CLI with the planned command interfaces. Unimplemented commands
  fail explicitly rather than producing fabricated acceptance results.
- Separate unit/integration harnesses. Missing native reference evidence fails explicitly.

Build versions, package digests and setup results are in
[build-environment.json](../../fixtures/manifests/build-environment.json) and
[desktop-packages.json](../../fixtures/manifests/desktop-packages.json).
The desktop libraries were extracted locally; no system package installation or
package maintainer scripts were run. GUI execution and packaging remain later tasks.
Cargo currently reports unused dependency warnings in the unfinished boundary crates.

## T009 completed reference inspection

`references/openbis/.downloads/openbis-release-7.0.0+1782999440.tar.gz` is downloaded
and checksum-verified against [sources.lock.json](../../references/openbis/sources.lock.json).
It includes a Java API/shared source ZIP (3,377 Java entries, 1,261 unique source paths), 65 Python client files and
1,021 JavaScript client files; see [the source inventory](../../references/openbis/api-sources.json).
The extracted Java source ZIP has a recorded digest. The installer tarball contains
`openBIS-installer.jar` and launcher/configuration files. The JAR has 62,277 file entries;
its seven service packs contain 2,683 files. All were inventoried and hashed. The selected
API/client sources and license texts are extracted under `.downloads/inspected-7.0.0/`.
Duplicate ZIP names are retained separately; the repeated Java source paths have identical
contents. Server artifacts include compiled JAR/WAR files, configuration and plugins.

`tools/inspect_reference_archive.py` validates archive/member checksums, rejects unsafe
paths and links, stages extraction and preserves existing local edits. Sixteen tests cover
these behaviors, including duplicate/aliased ZIP entries. `tools/InspectOpenbisPacks.java`
reads the pinned IzPack payload into indexed blobs without running installer actions.
The verified real installer was read with locally extracted OpenJDK 21; no system package
changes were made. Full setup checks (`make check`) passed. Evidence is recorded in
`artifacts/acceptance/t009.json` and the linked source/tooling manifests.

Complete server/repository source coverage and the release build's Git commit remain
unverified. Optional source helpers support safe archive extraction and full Git tree
verification, with synthetic tests covering identity, unsafe paths and local-edit
preservation. The ETH host timed out and Software Heritage Vault job `423156540` was
pending at the last check; these observations no longer block tarball-based preparation.
Additional source may be sought for specific unresolved behavior.

The previous run stopped under T009's former complete-source requirement. Its historical
`artifacts/acceptance/setup.json` records that stop; this revised plan supersedes that
blocker without changing the recorded build/test results or task completion count.
No checklist review markers were changed. No extension hooks are configured.

## T010 completed runtime prerequisites

The packaged build identifies itself as `7.0.0:1782999440:clean`. Its database library
defaults to PostgreSQL majors `11 15 18`, resolving the documentation conflict in favor
of 18; server class-file major 65 requires Java 21. Pinned images verified Temurin
21.0.13.1+2 and PostgreSQL 18.7. A fresh temporary PostgreSQL cluster initialized, started,
answered a version query and stopped without network access or a version-check override.
The [runtime manifest](../../fixtures/manifests/openbis-7.0.0-runtime.json) and
`artifacts/acceptance/t010.json` record build, image and probe evidence.

Compose image settings and the PostgreSQL 18 volume layout are reconciled. The T010
manifest retains its historical pre-installation state; T011 records the subsequent
native installation. The broader control/identity Compose profile remains unfinished. The local rootless engine has one UID mapping and required
an unprivileged nested namespace for its probes. This does not certify filesystem fencing
or production ownership behavior.

## T011 completed native reference

`xtask fixture prepare` verifies the archive and selected service-pack digests, preserves
existing roots/containers, runs the native installer in a fresh isolated directory, creates
private credentials and starts PostgreSQL, AS, DSS and AFS. The AFS adopts the registered
DSS storage UUID. `fixture inspect` queries live catalogs and native authentication,
checks migration results and shared storage identity, and records schemas, constraints,
indexes, triggers, functions, sequences, configured scripts/types and storage journals.
The [fixture manifest](../../fixtures/manifests/openbis-7.0.0.json) records native versions
`213` (openBIS), `001` (messages), and `010` (path-info). Session tokens and credentials
are removed from exported evidence. The source commit remains unknown.

The Rust CLI embeds the Python reference driver; all host roots come from an explicit
configuration file. Preparation passed under a path containing spaces/non-ASCII text and
a changed native mount. Inspection also passed from `/tmp` using file-relative settings
and a relocated binary in a read-only directory. This is tooling evidence, not the full
Q03 product/client gate. Full `make check` passed (53 Python unit checks, five CLI checks),
and one Rust plus one Python integration prerequisite check passed. These prerequisite
checks do not assert OpenMIS compatibility. Evidence: `artifacts/acceptance/t011.json`.

The broader Compose control/identity configuration, production writer fencing and all
OpenMIS product behavior remain unfinished.

## T012 completed native seed observations

`xtask fixture seed` embeds the native observation driver and pinned seed profile. It
creates custom metadata definitions, all 16 inventoried value types, multivalued
references/vocabularies, a unique assignment and semantic annotation; records custom,
shared and project placements, relations, generated identifiers, history and native
delete/restore/freeze behavior; checks observer grants and protected internal types.
DSS physical/container/linked datasets and immutable bytes are observed alongside AFS
mutable files, snapshots, trash and unavailable paths. Repeated reads preserve observed
research state. Native API errors are checked rather than treating transport failures
as successful negative cases.

All 12 required scenarios passed on a fresh fixture. Each inspection retains a separate
snapshot; all retained hashes were verified after seeding. Existing seed attempts are
never overwritten. Full `make check` passed with 62 Python unit checks and five Rust CLI
checks; both integration prerequisite checks also passed. Evidence is recorded in
`artifacts/acceptance/t012.json`. Optional archive, imaging, proteomics and ELN plugin
profiles are not enabled or certified. These are native reference observations, not
OpenMIS differential acceptance.

## Resume

```bash
source dev/environment.sh
export OPENMIS_FIXTURE_CONFIG="$PWD/dev/local/fixture.json"
export OPENMIS_FIXTURE_MANIFEST="$PWD/fixtures/manifests/openbis-7.0.0.json"
cargo run --locked -p xtask -- fixture inspect --all
```

Continue with T018 authentication boundary tests and T019 recovery/fencing tests. The shared DTO and boundary tests
pass, including all 416 corpus cases in both generic validation and typed round trips.
Contract Clippy, WASM build, Python unit/lint/type checks and formatting pass. The registered configuration/HTTP tests pass. T017’s full check passed; the new T018
authentication boundary tests now pass; persisted session/HTTP integration remains T022. Evidence: `artifacts/acceptance/t013.json` and
`artifacts/acceptance/t014.json`.

T015 checks all 96 operation IDs, result mappings and ownership entries, verifies generated
DTO freshness and enforces the declared dependency boundaries. Nine packages pass; three
boundary tests and six CLI checks pass. Exact path/endpoint review entries are documented
in `docs/constant-reviews.json`. Full operation coverage correctly fails while handlers,
client methods and behavioral cases are missing. Evidence: `artifacts/acceptance/t015.json`. The test harness now uses the release bundle
SHA-256 and accepts an unknown source commit. No optional source-server recovery or full
archive download is required. Fresh preparation requires a new output root/container
prefix; see [native fixture configuration](../../dev/README.md).

Current local source/tooling checks are `make check` (with desktop libraries available).
Native integration, compatibility, GUI workflows, SDK conformance, performance and
participant-based usability have not passed and must not be inferred from setup checks.

## T016 completed control-store foundation

Embedded SQLx migrations create only the separately verified control database schema.
Migration-owner and runtime credentials are distinct; runtime connections check actual
identity and migration checksums. Initialization rejects privileged/mismatched principals
and non-control objects before DDL. Installation registration is durable/idempotent and
starts at epoch zero with openBIS active and OpenMIS read-only. No write-enabling
transition is exposed before fencing is implemented.

Three real PostgreSQL integration tests passed on a fresh separate container, including
rejection of the native database and a nonempty sentinel database. Native schema
inventories remained identical and neither rejected database acquired control objects.
The configured control root contains spaces/non-ASCII text and uses a different private
mount. Only the verified native/control fixtures remain active.
`tools/control_fixture.py` provides repeatable explicit preparation/testing; see
`dev/README.md` and `fixtures/manifests/control-fixture.json`. Clippy, architecture,
contract/freshness, formatting and Python checks passed. Evidence:
`artifacts/acceptance/t016.json`. Production ownership/fencing remains unverified.

## T017 completed read-only server foundation

One typed configuration path serves `config check`, `serve` and `worker`, with strict
precedence, explicit path bases, separate/redacted credentials, root ownership/overlap
validation and no native write probes. Native reader admission checks actual database
identity and rejects writable principals/reachable roles. Pools, bodies, concurrency and
deadlines are bounded. The server performs no migrations or installation registration.

Typed health/capability handlers and safe problem responses are registered. Capabilities
require authentication: provider/session integration remains T020–T022, so the positive
handler test uses trusted context injection. Only two foundation operations are declared;
no native/model features or write capability are advertised. Worker dispatch remains
disabled. JSON tracing excludes request contents, credentials and database errors.

Ten configuration tests and six HTTP tests passed. A repeatable private-network test
started the same binary under two distinct listener/settings roots with spaces/non-ASCII
text, read-only application files and native mounts, and unrelated CWD. It rejected a
writer credential, started/stopped the read-only worker, verified secret-free logs, and
compared selected research-row fingerprints plus the complete public relation inventory.
The temporary database reader/grants were removed afterward. This is partial Q03 evidence,
not independent full native installations or client relocation acceptance. Full `make
check` passed, including 609 Python unit checks. See `docs/server-configuration.md`,
`tools/server_fixture.py` and `artifacts/acceptance/t017.json`.

## T018 authentication boundary tests defined

Nine deterministic tests now specify explicit existing-identity mapping, no first-login
administrator, native identity validity, expiry/revocation boundaries, cookie Origin/CSRF
checks, bearer exemption, current scope/grant checks, hidden-resource non-disclosure,
protected writes and operation-result visibility after revocation. They are registered
as the server `auth` target and included in the integration command. The first run fails
on the absent authentication/authorization modules, as expected before T020–T022. This
is test-first evidence, not authentication acceptance. Provider protocol, persisted
sessions and HTTP cookie transport tests are still required by those implementation tasks.
T019 recovery tests can proceed independently; the authentication dependency chain is
T018 → T020 → T021 → T022.

## T020 authentication providers and native identity lookup

OIDC authorization-code/PKCE uses openidconnect 4.1.0; LDAP credential binding uses
ldap3 0.12.1 with explicit Rustls AWS-LC configuration and normal native certificate
roots. Required provider configuration, exact redirects and subject bindings are loaded
centrally from an explicit file; worker processes omit provider secrets/discovery.
Provider credentials never become native identities or privileges implicitly. Native
lookup reads persons and direct/group-derived scoped grants in read-only transactions;
unknown users and unsupported roles fail explicitly. The verified native project-user
matching policy is `.*`; other Java matching policies are rejected until supported.

Four protocol tests passed against signed local OIDC responses and real OpenLDAP,
covering valid exchanges and rejection of mismatched state/claims/signatures/token
hashes, invalid/empty LDAP credentials and unavailable TLS without plaintext fallback.
Two real PostgreSQL tests matched the seeded administrator and group-based observer
identities; native catalog inventory stayed unchanged. Eleven configuration and six
HTTP tests pass, along with scoped Clippy, architecture and Python lint.
See `artifacts/acceptance/t020.json` and `docs/server-configuration.md`. Enterprise TLS
provisioning is installation-specific; device-code/native file-auth flows remain
unsupported and are not advertised. Persisted sessions/HTTP login remain T022; the
T018 boundary suite is still intentionally red until T021/T022. T019 recovery tests
remain pending on the independent coordination path.

## T021 reusable authorization boundary

Pure domain checks distinguish record read/edit/delete/freeze rights, instance/space/
project scope, shared-record access, metadata administration, protected definitions,
relationship targets/file owners and principal-scoped operation results. Identity expiry
and fresh grants are inputs. Native enum hierarchy and sample authorization annotations
were inspected from the pinned server JAR, and the space observer's shared-record read
was checked through the native API. There is no implicit system-user bypass.

Read checks obtain fresh repeatable-read snapshots. The transaction-boundary adapter
reloads identities and grants in the caller's canonical transaction; coordinator tasks
remain responsible for locking/fencing and invoking it immediately before their decision.
A real PostgreSQL test temporarily removed a group membership inside one transaction,
observed denial, rolled back and verified that the original grants were restored.

Four domain tests, nine authentication boundary tests and three native access tests pass.
Scoped Clippy and architecture checks pass. The small session expiry/CSRF policy module
needed by these tests is present, but T022 persistence, cookies and login routes remain
unimplemented. Evidence: `artifacts/acceptance/t021.json`. Entity-specific lifecycle,
capability and full differential authorization acceptance remains in the later story tasks.


## T022 persisted sessions and HTTP authentication

Implemented all six authentication routes, shared control-database sessions and single-use
OIDC challenges. Session credentials use established random generation and SHA-256 digest
storage; control SQL statement logging is disabled. Browser cookies use the `__Host-`
prefix, Secure/HttpOnly/SameSite=Lax, exact-origin login checks, a separate OIDC browser
binding, and CSRF tokens on mutations. The public contract now states the exact cookie,
completion fields, CSRF response header, and refresh behavior.

Bearer credentials are returned only on new issuance/rotation. Refresh uses an atomic
compare-and-swap and preserves absolute expiry; concurrent refresh has one winner.
Expiry, revocation, provider binding and native identity/access are rechecked across
processes. Cookie/bearer substitution, ambiguous credentials, reused challenges, unsafe
origins and unmapped identities are rejected. Session/challenge capacity is configured
and enforced in the shared store. Migration 0003 revokes early development sessions that
lack the authenticated provider subject; server startup never performs migrations.

Two real control-store tests, three HTTP integration tests (OIDC and actual OpenLDAP),
and four provider protocol tests pass. The HTTP tests use separate API states against
shared PostgreSQL and the native identity directory. They verify logout, refresh,
inspection without existing-token disclosure, CSRF, mapping removal and credential mode
boundaries. The isolated LDAP container publishes no ports and is stopped after testing.
Native and rejection-database schemas remain unchanged. `make check` passes; final scoped
Clippy and control tests also pass after disabling SQL statement logging. Evidence:
`artifacts/acceptance/t022.json`. Recovery/fencing, mutation routes and graphical clients
remain unfinished; session acceptance does not certify native compatibility.


## T019 recovery and fencing scenarios defined

Registered `cargo test -p xtask --test recovery` (also in `make test-integration`) with
nine test groups covering C06–C13, cancellation before/after commit, same-key replay after
response pruning, stale preconditions, principal visibility, all supported publication
readers and live stale database/storage writers. Tests invoke the actual fixture CLI from
an unrelated working directory, select explicit fault points and require a unique bounded
`openmis.recovery-evidence/1` report tied to the pinned release. Their assertions require
two PostgreSQL participants and POSIX storage, measured ordered events, immutable decisions,
state/effect observations and verified denial of old sessions, credentials, role paths,
network access and file descriptors. A boolean success label cannot satisfy the report.

The fixture scenario executors remain deliberately unimplemented until T025/T027/T028.
All nine groups currently fail at that boundary, without skips or fabricated reports;
the six existing CLI tests and scoped Clippy pass. This completes authoring/registration,
not recovery acceptance. The future executor must perform actual fault injection and
participant observations; emitting expected JSON is not an implementation. Diagnostics
are retained in unique temporary directories. Evidence: `artifacts/acceptance/t019.json`.


## T023 durable operation identity and replay receipts

Implemented control-only operation persistence, canonical request digests, principal/key
uniqueness, allocated result references, resource sets, revision-checked state transitions,
shared pending-capacity admission and seven-day response pruning. Concurrent replicas
serialize each idempotency key and resolve replay before fresh preconditions. A changed
intent conflicts; a different principal has a distinct key namespace. Pruned receipts keep
permanent request/target/result identity and never execute fresh admission again. Database
guards reject ordinary tombstone deletion, identity changes, decision reversal and
terminal-state restart. Debug output omits request/result bodies.

Fresh validation is an injected callback; its owning coordinator must retain canonical
locks through prepare. Native allocation, lock acquisition and fresh permission checks
remain adapter/service responsibilities. Commit/abort and terminal transitions require
crate-private decision/publication permits that T024 and later resolution modules will
construct from durable evidence. No public boolean can claim that preparation or
publication succeeded. No native mutation worker or endpoint has been enabled.

Two state/identity unit tests and five real operation-store tests pass, including concurrent
admission, capacity races, stale epochs/revisions, principal separation, recent retention,
pruned replay and immutable tombstones. A separate `operation-store-fixture` control
installation is explicitly enabled only for these store tests; it performs no native
writes and does not establish writer fencing. The original read-only control fixture's
three initialization/rejection tests pass after explicit migration upgrade. Full
`make check` passes. Evidence: `artifacts/acceptance/t023.json`. T019 recovery scenarios
remain expected failures until their real fault executors and coordinator exist.


## T024 PostgreSQL participants and immutable decisions

Implemented complete per-operation participant declarations, cluster-wide prepare capacity
reservations, verified configured database inventories, prepare/resolve drivers and an
ordinary-transaction immutable control decision log. Database roles are explicitly selected,
non-superuser and cannot own schemas or manage roles. Identity checks include cluster system
identifier, database and current/session role. Duplicate database aliases and inconsistent
cluster budgets are rejected. No API or native mutation worker is enabled by these drivers.

A native full transaction ID is persisted before business SQL. Prepared state is observed
independently with matching GID/owner/database/XID; all participants must prepare before
COMMIT. Independent control connections read decisions and intended results without
reexecuting requests. Resolution observes native transaction status, keeps unknown outcomes
unresolved and detects contradictory outcomes. Large response bodies remain prunable;
immutable decisions retain digest and stable identity. Migrations 0005/0006 affect only the
control database; runtime users cannot delete participant evidence or change decisions.

Seven real PostgreSQL integration tests pass against two scratch participant databases,
including concurrent repeated resolution, partial preparation, abort, capacity, identity,
active unprepared transactions and a deliberate external rollback after COMMIT. That
incident's decision and unresolved reservation remain in a separate retained control
database. Four coordination unit tests, five operation regressions, three control upgrade
checks and full `make check` pass. Native/sentinel schemas remain unchanged. Evidence:
`artifacts/acceptance/t024.json`. T025 fencing and later native result/publication checks
remain required; this is not recovery or native compatibility acceptance.


## T025 managed-generation fencing

Implemented separate database, local runtime and durable ownership fencing modules plus
`xtask fence --config <absolute-private-config>`. The installation controller serializes
attempts, blocks writes before physical actions and checks the complete configured resource
set. Only actual driver proofs can advance the recovery epoch; pending operations become
recovering and ordinary write admission remains blocked. Migration 0007 retains immutable
fencing inventories and completed evidence in the separate control database.

The database controller disables retired logins, removes alternate role paths, terminates
sessions, verifies their absence and preserves prepared transactions. Normal participant
connections now reject other login-role membership and ownership of non-public schemas;
both gaps have observed failing regression tests and passing fixes. A separate restricted
recovery identity successfully assumes the NOLOGIN original owner and resolves a recorded
COMMIT without rerunning business updates.

The local Podman profile verifies private namespaces, empty capabilities, no-new-privileges,
read-only root, exact mounts and disabled restart. It terminates the entire private process
namespace and removes its immutable ID. Tests prove that a descendant's open descriptor
cannot resume writing and that the ID cannot restart. Runtime enumeration catches omitted
containers, including stopped ones, and verifies an empty old generation before takeover.
This covers the documented managed-container profile, not arbitrary host writers or remote
supervisors; the initial openBIS handover remains a separate task.

One database test, one storage test and two combined controller tests pass, including the
operator CLI from outside the checkout with file-relative private settings. Missing proofs,
an omitted container and an unavailable participant leave the epoch unchanged and writes
blocked. Seven participant regressions, both three-test control initialization/upgrade
suites, seven CLI checks and full `make check` pass. The controller fixture uses only a
private Unix socket and scratch databases; native/sentinel schemas remain unchanged.
Evidence: `artifacts/acceptance/t025.json`; operating limits and configuration are in
[writer-fencing.md](../../docs/writer-fencing.md). Automatic recovery/publication and the
T019 C06–C13 scenario executors remain unfinished, so no recovery or full compatibility
acceptance is claimed. Interrupted retirement without retained runtime proof stays blocked
for operator investigation.


## T026 durable storage participants

Implemented separate normalized-intent, anchored-filesystem, control-reservation and
journal modules. Explicit roots, owner/group/modes and resource budgets are injected.
Staging is streamed and synchronized outside native roots. Preparation leaves native
paths unchanged; decision replay uses recognizable inode/content versions and atomic
non-overwriting renames, retains before-images and never reverses COMMIT. Partial ABORT
cleanup is idempotent. Unknown/missing objects preserve the decision and remain unresolved.

Migration 0008 records immutable bindings/intents/artifact claims and durable path claims
in the separate control store. Ordered per-path descriptor leases bridge precondition
validation and admission; siblings remain independent. Batch SQL reserves paths without
per-component round trips. Blocking work retains its budget and leases after async caller
cancellation. Path claims remain until coordinated publication; participant resolution
still cannot issue a success/completion permit.

The supported Linux profile requires durable synchronization and same-mount atomic rename.
It rejects path escapes, mutation symlinks, hard-linked files, special files/permission
bits and extended metadata/ACLs rather than discarding unsupported attributes. Native
layout interpretation, public transfers, abandoned-stage expiry and full version retention
remain later adapter/transfer tasks. Worker assembly must validate its complete root
inventory; the fencing controller now verifies all registered directory identities,
non-overlap and actual writable-mount coverage before retirement and before takeover.

Ten real storage tests, two extended fencing/controller tests, five operation regressions,
seven PostgreSQL participant regressions, both three-test control initialization/upgrade
suites and full `make check` pass. Storage tests cover four commit interruption boundaries,
partial abort cleanup, conflicting/sibling path claims, stale owners, missing payloads,
unsafe layouts/metadata, input failures and cancellation during blocking publication.
The fencing tests also verify blocked recovery access is available only after a completed
physical fence; fixture DDL is serialized to avoid concurrent ACL updates.

Evidence: `artifacts/acceptance/t026.json`; operating limits and lifecycle responsibilities:
[storage-participant.md](../../docs/storage-participant.md). Controlled storage interruptions
are not complete process-crash/power-loss acceptance. T027/T028 coordinator/recovery and
reader barriers remain unimplemented; no production mutation routes are enabled.


## T027 durable mutation orchestration and fenced recovery

Implemented complete inventory assembly, native validation locks, intent-before-effects,
resource claims, preparation/decision ordering, mandatory pre-prepare revalidation and
native result verification. Same-key retries return existing operation identities before
fresh preconditions. Decided operations can resume within the current generation without
reexecuting business writes; failed verification retains the decision and recovery state.
Migration 0009 adds coordinated-operation identity and durable resource reservations.

Restart recovery requires completed physical fencing and complete participant inventories.
Restricted recovery identities assume only the original NOLOGIN database owners, verify
cluster/GID/XID identity and reject undeclared prepared transactions. All native resources
must be observed before selecting ABORT for work without a decision. Existing COMMIT is
never reversed. Resolution proofs retain all resource/path claims and cannot expose success;
reader barriers and atomic completion remain T028. Production writes remain disabled.

Four coordinator tests, nine fenced recovery scenarios in one test group, two fencing/CLI
regressions, seven participant regressions, five operation regressions, both three-test
control upgrade suites and full `make check` pass. Tests include two native databases and
storage, seven interruption boundaries, precondition/verification rejection, repeated
resolution, incomplete/overlapping inventories, conflicting resource claims, contradictory
COMMIT evidence and undeclared prepared work. Incident fixtures remain unresolved for
investigation. Database fencing and managed-process retirement are actual; coordinator
interruptions use controlled callbacks. Full actual coordinator-child crashes, publication
consumers and the T019 C06–C13 executors remain required for the foundation acceptance gate.

Evidence: `artifacts/acceptance/t027.json`; API and ownership responsibilities:
[mutation-coordinator.md](../../docs/mutation-coordinator.md). Continue with T028.


## T028 consistent reader permits and atomic publication

Implemented durable per-resource versions and shared query barriers, established in the
same control transaction as accepted mutation intent. Read-only callbacks capture versions
before native access and revalidate them before exposing bounded JSON results. A complete
write during the read still invalidates it. Explicit scopes cover record/history/relationship
and search consumers; unrelated record writes remain concurrent while a shared search waits.
Services must perform nondisclosing access checks before waiting and recheck current native
authorization inside their read callback. Public story handlers remain later tasks.

Read-only file capabilities verify configured root identities, authorize and pin an exact
committed inode under a read permit, then return bounded positional chunks from that same
file. Replacement/unlink cannot switch versions; stale paths, symlinks, in-place changes,
expired streams and exhausted budgets fail explicitly. All roots and concurrency/time/size
budgets are injected; no staging/state writable capability is given to readers.

Migration 0010 adds permanent monotonic versions, immutable operation scopes and durable
barriers, with direct-target backfill for earlier coordinated work. Publication requires
an opaque native-verification proof and current ownership. One transaction verifies all
participant outcomes and claims, checks the intended result digest, advances versions,
releases read/write/path claims and writes the completed/failed receipt. An injected receipt
failure rolls the whole transaction back. A stale-epoch proof is rejected; fenced recovery
can complete publication while ordinary mutation admission stays blocked.

Six publication tests, four coordinator tests, nine fenced recovery scenarios in one group,
ten storage regressions, five operation regressions, both three-test control upgrade suites
and full `make check` pass. Tests cover three partial publication points, all consumer kinds,
pinned old/new streams, read-time version changes, shared search scopes, atomic rollback,
old/new epochs, root/path/version/stream failures and bounded reads. Evidence:
`artifacts/acceptance/t028.json`; protocol details: [publication.md](../../docs/publication.md).
Actual coordinator-child crash executors, full C06–C13 acceptance and native product reader
handlers remain unfinished. Production writes remain disabled. Continue with T029.


## T029 durable job claims and bounded worker dispatch

Implemented separate durable admission requests and accepted-operation links, canonical
principal/key identity, shared pending/running budgets, epoch/attempt leases, monotonic
per-attempt progress, pre-admission rejections and permanent job tombstones. The trusted
worker links a job in the operation intent transaction before business effects. Native
participants, decisions and publication require its current live claim. Terminal job cleanup
uses only immutable operation receipts and never makes a stale claim executable again.
Migration 0011 remains confined to the control database; request bodies are pruned on
job completion/rejection while original identities remain.

Expired claims cannot renew or change owners within a generation. Reclaim requires completed
physical fencing: unaccepted requests return to the blocked admission queue; accepted work
gets recovery claims exposing only its operation ID. A new fence attempt invalidates the
prior completed proof immediately, fixing an observed repeated-generation regression.
Existing COMMIT decisions still complete exactly once; queued requests cannot bypass
ordinary admission while recovery is blocked.

The server worker has registered-kind dispatch, bounded local slots and database I/O,
heartbeat renewal, execution deadlines and graceful shutdown. Interrupted work keeps its
durable claims and reservations for fencing/recovery. Typed configuration and the fixture
example document queue/lease/timing limits; API processes still load no native mutation
credential. The executable currently runs an empty native registry in idle mode until
story-specific compatibility gates pass.

Three queue tests, one actual fenced job recovery test, three worker dispatch tests,
twelve configuration tests, four coordinator regressions, nine fenced recovery scenarios,
two fencing/CLI regressions, six publication regressions, five operation regressions,
both three-test control upgrades and full `make check` pass. The configuration suite
was rerun without integration-only environment variables after its strict unknown-key
check correctly rejected a mixed invocation. No native/reference schema was changed.
Evidence: `artifacts/acceptance/t029.json`; protocol: [jobs.md](../../docs/jobs.md).
Actual coordinator-child crash executors, full C06–C13 acceptance and native service
handlers remain unfinished. Production writes remain disabled. Continue with T030.


## T030 operation inspection and durable cancellation

Implemented authenticated list/get/cancel routes with current principal/administrator scope,
injected canonical target visibility, hidden-target 404s, typed results/errors/pruned
identities, ETags, 202 status locations and non-cacheable responses. Native story visibility
adapters are still unregistered; unknown kinds are hidden. Pagination checks visibility before
exposing continuation, binds opaque expiring cursors to the caller/query, and bounds scan,
row and response work. Current HTTP receipts omit the optional job progress snapshot.

Cancellation registration and the immutable decision writer share the original operation
lock. A registration produces its own control-only receipt, preserves exact retry identity,
and forces the original decision to ABORT. It never claims native cleanup has completed.
The original becomes cancelled only after all participants resolve, verification passes and
publication releases its barriers atomically. COMMIT remains irreversible. Fenced recovery
honors an accepted cancellation with prepared participants but no decision. Migration 0012
changes only control tables; runtime cannot clear the cancellation flag.

Two cancellation store tests, one cursor/access test, four coordinator regressions, three
job regressions, one fenced job recovery and seven publication tests pass; the new publication
group covers four cancellation timing/recovery scenarios against both PostgreSQL participants
and actual files. Four HTTP groups and four provider tests pass in the private native network
with real LDAP and controlled OIDC, including result pruning, access revocation and too-late
cancellation. Main control upgrades (three tests), operation regressions (five tests), full
`make check` and static foundation coverage (11 handlers/case bindings) pass. Initial HTTP
runs exposed incorrect fixture invocation: host-native access timed out, and a container run
lacked LDAP settings. Both were corrected by the complete private-network fixture runner.

Evidence: `artifacts/acceptance/t030.json`; semantics and limits:
[operations.md](../../docs/operations.md). Actual coordinator-child crash acceptance, product
native handlers and full compatibility remain unfinished. Production writes remain disabled.
Continue with T031.


## T031 shared browser UI and relocatable assets

Implemented the Leptos route shell, login/callback, session and capability negotiation,
operation lists/status/cancellation, typed transport and session-generation guards.
Cookie/CSRF authentication stays in the browser transport; future desktop transport uses
the same public interface. Runtime bootstrap changes deployment endpoints without rebuilding
the bundle. The server loads explicitly configured packaged assets through anchored handles,
with bounded sizes, a strict file inventory, CSP, cache policy and no checkout dependency.

The browser transport limits active requests, streamed response size and request duration.
Polling is bounded; uncertain cancellation retains its original identity and never silently
repeats a mutation. Late responses cannot restore a signed-out user's view. Keyboard controls,
focus, live status, 200% zoom and responsive layout are included. Visual inspection exposed
a stale cancellation notice after terminal cleanup; an observed failing regression now passes.

Three transport/state tests, thirteen configuration tests, the asset relocation/bootstrap test,
four actual Chromium browser cases, WASM Clippy/build and full `make check` pass. The burst
case yields between clicks to exercise overlapping fetches; same-tick clicks are coalesced by
the UI. Browser tests use controlled API fixtures under CSP and the actual packaged WASM;
real provider/native HTTP coverage remains separately recorded under T030. CI now checks the
WASM-specific code with Clippy. Evidence: `artifacts/acceptance/t031.json`; interface and build
instructions: [ui.md](../../docs/ui.md). Desktop integration and research screens remain their
later tasks. Production writes remain disabled. Continue with the actual-crash T032 gate.


## T032 foundation acceptance and actual process crashes

Implemented embedded fixture orchestration, bounded private worker configuration and actual
Rust coordinator/storage processes. Every crash case records durable state before SIGKILL;
recovery uses the real installation fencing CLI and measured database/filesystem outcomes.
Twenty-one scenarios in eleven test groups pass, including two crashes between file-renaming
steps, response loss, cancellation, separate-process replay/pruning, current HTTP receipt
visibility, all reader permits, pinned old/new downloads, prepared-capacity rejection,
expired leases with live sessions/descriptors, three incomplete fences and a contradictory
native outcome. Ordered controller events record successful physical proofs before takeover.

The tests found and fixed two product issues: recovery rejected terminal receipts from the
original epoch after a successful fence, and an incomplete fence did not mark pending work
as recovering. Terminal receipts now replay without ownership reassignment; a fence marks
pending lifecycle state while preserving epoch and decision until every proof succeeds.
A report query typo and missing recovery membership for a fixture alias were corrected;
retained incident evidence was not hidden with rollback or cleanup.

The original T019 test combined incomplete physical fencing with native ambiguity discovered
after a successful fence. These are now separate cases: the former cannot transfer ownership;
the latter may have a recovery epoch but must retain COMMIT, barriers and unavailable results.
Declared-participant preservation is compared with the actual checkpoint inventory.

Twenty-one coordination test groups (including nine controlled fenced-recovery scenarios),
four real provider tests, four HTTP groups, three control initialization checks, three native
access tests and two session tests pass. Full `make check`, final scoped Clippy, formatting,
architecture and schema/foundation coverage pass. The unchanged browser package retains its
four passing Chromium cases from T031. The recovery matrix runs from unrelated directories
with spaces/Unicode; control and native schemas remain isolated. New regression fixtures use
a fresh cluster because failed-fence/contradiction cases deliberately retain prepared work.

Evidence: `artifacts/acceptance/foundation.json` (21 copied case reports and source/log hashes)
and `artifacts/acceptance/t032.json`. Setup and scope: [recovery-fixtures.md](../../docs/recovery-fixtures.md).
Q01/Q02/Q05/Q06/Q07/Q08 pass only their applicable foundation subsets; full deployment,
SDK/desktop relocation and BAM tooling checks remain their owning tasks/T149. No production
worker topology, native record mutation compatibility or hardware power-loss certification
is claimed. Production write admission remains disabled. Continue with T033–T035 tests.

## T033–T035 completed US1 test definitions

Eight registered `native-compatibility` test groups define 29 native scenarios for
C01–C04 and C14–C16: independent native observations, unchanged research/schema/file
inventories, scoped access and revocation, unsupported profiles, both handover
directions with residual sessions and external mutators, interrupted/reversed
transitions, native record mutations and a repeated bidirectional cycle.

The test binary compiles; all eight groups currently fail explicitly because the
US1 executors are unimplemented. This is the intended test-first state, not passing
compatibility evidence. The existing eight CLI tests still pass. T036–T054 must
implement the adapters, transitions and actual measurement executors before these
cases can pass or a native capability can be advertised. Evidence:
`artifacts/acceptance/t033-t035.json`.

## T036 completed organizational mapping

Pure domain space/project types and schema-213 readers preserve public native IDs,
scoped project codes, internal keys for authorization, nullable descriptions and
modifiers, microsecond attribution, freeze flags and native ownership. Bounded
keyset readers use bound IDs and caller-owned snapshots. Row revisions include
native fields and tuple identity with timezone-independent timestamp inputs.

Two real PostgreSQL integration groups pass, covering the independently queried
native rows, paging, missing/injection-shaped IDs, null/empty/Unicode descriptions,
project moves, revision changes and rollback preservation. Scoped Clippy and
architecture checks pass. These are low-level mappings; authorization/publication
composition and full resource revisions remain T041. No new public capability or
production write admission is enabled. Evidence: `artifacts/acceptance/t036.json`.

## T037 completed research/value mapping

Object and collection readers preserve permanent IDs, shared/space/project/collection
placement, component containers, custom types, native deletion/freeze state, metadata
and attribution. Shared property mapping distinguishes ordered arrays from native
unordered multi-reference/vocabulary membership and preserves exact integer, real
and JSON text. Absent properties, empty strings/arrays and JSON null remain distinct.
Unknown value kinds or unrepresentable array elements fail explicitly.

Three real native test groups pass, including comparison with the frozen native API
seed observations, scoped placement, timezone-stable reads/revisions, and transactional
empty/null/omission changes followed by rollback. Scoped Clippy passes. The mapper
requires a caller-owned stable snapshot; resource authorization, complete revision
composition and public endpoints remain later tasks. Evidence: `artifacts/acceptance/t037.json`.

## T038 completed dataset metadata mapping

Dataset mapping preserves object/collection ownership, native validity, attribution,
type/properties, DSS/AFS identity, physical locations, linked content copies and
container kind. Physical archive states follow the bundled Java enum; completeness
follows the native T/F/U domain constraint. External addresses and native locations
are retained verbatim without resolving or fetching them. Datastore session tokens
are not selected. Metadata availability never substitutes for a verified file read.

Two real PostgreSQL groups pass for physical/link/container/AFS rows, independent
native seed observations, scoped ownership, timezone invariance, six archive
statuses, three completeness states and native rejection of an unknown status.
Transactional probes roll back. Scoped Clippy passes. Storage access and lifecycle
mutation semantics remain T044/T046. Evidence: `artifacts/acceptance/t038.json`.

## T039 completed native metadata definitions

Typed metadata readers preserve entity types, property definitions/assignments,
semantic annotations, type groups, vocabulary/term labels, official status, ordinals
and source URIs. Native groups and value inheritance are not relabeled as provider
ancestry. Provider-specific units/ancestry remain preserved in native metadata and
are interpreted by the later catalog importer. Required behavior includes native
generation, uniqueness, references, patterns, schema/transformation rules and exact
script source identities. Reading source never executes or approves it.

Three real native definition groups pass against the frozen catalog and live
vocabulary/annotation observations. A regression exposed script-availability changes
missing from type revisions; full native behavior revisions now cover them. Four
research groups also pass, including internal vocabulary namespace consistency.
Scoped Clippy and architecture checks pass. Full `make check` passed for T036–T038
before these definition changes. T040 must verify equivalents and block unknown
required behavior. Evidence: `artifacts/acceptance/t039.json`.

## T040 completed native validation

The pure domain validator enforces complete-record required/type/multiplicity and
protected-definition rules. The versioned adapter reloads native definitions and
current access, normalizes values, checks reference types/deletion/visibility,
vocabulary membership and assignment-level uniqueness. A reference denial checks
only identity/scope/type/lifecycle; malformed unrelated target properties cannot
produce a different error. Candidate code generation matches the measured native
continuous-prefix mode; actual serialized allocation remains T042.

Seven behavior groups pass against the actual fixture. Normalization matches 77
native API probes and 1,000 additional measured Java binary64 cases. The native
API probes and automatic-code probe removed their temporary records and preserved
the existing object inventory; native audit/session/allocation state advanced.
The contract now represents NaN/infinities and null array members explicitly.
Integer and JSON precision remains intact. Empty-versus-unset writes and unsupported
required scripts, schemas, transformations, patterns, inheritance or ancestry fail
explicitly. Existing empty values remain readable.

`make check` passed, including 619 Python tests and the Rust foundation checks.
The final reference error-ordering regression passes with the seven native groups,
and scoped Clippy passes. Five native research-value groups also pass. Evidence:
`artifacts/acceptance/t040.json`; behavior boundaries and reproduction instructions:
[Native validation](../../docs/native-validation.md). Production writes remain disabled.
T041 canonical authorized/publication-aware reads and T042 mutations are unfinished.

## T041 completed canonical reads

The shared reader supports authorized detail and bounded native-key browsing for
spaces, projects, collections, objects and datasets. It preserves the typed native
values and lifecycle/storage distinctions from T036–T039. It reloads grants, checks
all exposed reference targets and does not enter a publication wait for missing or
denied records. Protected re-selection rejects changes between admission and read;
the visible lookahead record and its references are included in publication scopes.

The coordination crate implements the adapter's injected `ReadBarrier` with actual
control-store snapshots, concurrency permits, deadlines and final epoch/version
checks. Query cursors bind the principal, kind and query/access/definition versions
without depending on individual page members. Record revisions also include effective
definitions and publication versions. Native record/property/storage/definition
transfer sizes are bounded before materialization. Transport serialization has a
separate byte budget in the later HTTP handlers.

Four native reader groups and one actual publication/reader integration group pass.
The latter covers ownership rejection, concurrency capacity, changed versions and
epochs, actual two-page native browsing and stale cursors. It creates fresh control-only
databases in the existing isolated control cluster; native schema remains unchanged.
`make check` passed with 619 Python tests and the Rust foundation checks; scoped
Clippy passed. Evidence: `artifacts/acceptance/t041.json`; design and reproduction:
[Canonical reads](../../docs/canonical-reads.md).

T042 native allocation/mutations, T049 public endpoints/cursor encoding and the
later search/filter/sort story remain unfinished. Production writes remain disabled.

## T042 completed core native record mutations

The versioned adapter now allocates native IDs, creates spaces, projects,
collections, objects/components and container datasets, and updates descriptions,
properties and metadata. It executes through actual coordinator participants,
retains native access/model/reference/record locks, checks public revisions and
rechecks current permissions and constraints before preparation. It preserves
native attribution, exact JSON/numeric/array values, property-row identities,
measured version increments, generated codes and parent timestamps. Missing native
configuration or unsupported behavior produces a rejection instead of a guessed
rule. Runtime settings and connections are injected; deployment paths are not
embedded in the adapter.

Explicit movement commands cover projects between spaces, collections between
projects, object placement and dataset owners. They include implicit descendants
and old/new parents in locks and publication scopes, and preserve native no-op
behavior. Project moves also reserve the global access scope. Combined placement
and metadata edits increment the root version once. Nested and cross-scope
components use their immediate container code and start at native version 1;
moving a container leaves its components in place. Project relocation changes
contained objects' identifiers/versions while retaining their modification time
and actor. The corresponding native probes were removed and existing research
records preserved; archived sources and observation digests retain provenance.

Integration on private copies verifies actual prepare/commit/abort, unpublished
reads, replay, stale revisions, identity expiry, changed model/owner state,
uniqueness, freezing, hidden locks and savepoint invalidation. It also checks
independent updates in the same project, all three native property tables and
placement/containment/project movements. Corrections made during this task include
consistent list/detail revisions and receipt validation before PREPARE. The earlier
malformed-receipt fixture incident was durably aborted; its evidence is retained.

Five allocation groups, four operation/code groups, two pure property-row groups,
three property-storage integration groups, four database/filesystem coordinator
regressions and the expanded native mutation integration pass. Full `make check`
passes with 619 Python tests plus the Rust checks. The final movement and quality
logs are `.cache/logs/t042-project-movement-complete.log` and
`.cache/logs/t042-project-full-check-fixed.log`.

This completes the core mutation primitive task, not the US1 round trip gate.
Relations, lifecycle, history and public dispatch remain T043–T045/T049. Linked and
physical registration require storage/transfer integration in T046/T102. Large
moves beyond the bounded related-record budget and unverified/protected states
are rejected explicitly. Production writes remain disabled and full compatibility
is not certified. Evidence: `artifacts/acceptance/t042.json`; reproduction and native
rules: [Native mutations](../../docs/native-mutations.md).

## T043 complete: semantic references and provenance

Native relation identities, authorized direction/kind-filtered listing and detail,
locked-revision removal and coordinated creation are implemented. Property-backed
semantic references remain separate from object/object and dataset/dataset
parent–child provenance. Semantic edits preserve unrelated members and use the
existing complete-property validation and native row allocation/reuse rules.

The native API probe recorded 18 observations, including four cycle/self-link
rejections, then removed its temporary records while preserving existing research
records and relations. Its archived source and observations are linked from
`fixtures/manifests/native-relations.json`. Sample relations use sequence IDs;
dataset relations use their real composite keys. Provenance edits update both
endpoints' modification attribution without incrementing their native versions.
Native freeze flags, protected types and reference cardinality remain enforced.

Reads repeat selection under publication permits, protect pagination lookahead,
and reject stale principal/root/filter-bound cursors. Revisions are consistent
between lists/details and across session timezones. Graph mutations retain a
nonblocking table lock through the coordinator decision and recheck bounded
reachability before prepare, preventing concurrent cycle creation. Identity,
permission, model and native-state checks also run before prepare.

Three pure rule/identity groups and three actual native read groups pass. The
expanded copied-native coordinator group passes creation/removal, preservation,
cycles, freeze and contention checks, publication, replay, stale revisions,
recreated dataset edge preconditions and expiry-induced abort. No prepared native
work remains after the group. Full `make check` passes, including 619 Python tests;
five external integration tests are excluded from that command and the relevant
native suites were run separately. The test orchestration now boxes its large
phase futures after the expanded combined test exposed an async stack overflow.

The committed semantic scenarios cover object references; T042 separately checks
all three owner property-table mappings. Graph mutations serialize per native
relationship table and reject work exceeding 65,536 reachable nodes or the
participant deadline. Native history, lifecycle, handover and public dispatch
remain later tasks. Production writes remain disabled and full compatibility is
not certified. Evidence: `artifacts/acceptance/t043.json`; rules and reproduction:
[Native relations](../../docs/native-relations.md).

## T044 complete: native lifecycle

Deletion and restoration now run through retained native locks and actual
coordinator participants. Research records use native deletion batches, original
root markers, owner/component cascades and attribution. Earlier independent
batches survive restoration. Empty spaces/projects are permanently deleted with
the native grant and foreign-key effects. Frozen/protected records, nonempty
organization targets, unsupported nested sample cascades and unavailable physical
archiver transitions are rejected before writing. Container archive/unarchive
remain verified native no-ops; physical and linked storage references are preserved.

The native probe recorded 38 outcomes, including nine rejections, and removed its
temporary hierarchy while preserving existing records and uploaded bytes. Tests
cover the supplied-versus-untouched distinction for references to trashed objects,
stale plans, savepoint rollback, actor expiry, replay, independent batches,
pre-publication reads and deletion of the actor's own scoped space. No prepared
native transactions remain after the coordinator group. Bounded SQL selections
check byte sizes before transferring native state. The probe resolves its DSS
endpoint from the registered datastore rather than embedding a host or port.

T044 supersedes T041's negative-read behavior: missing and hidden record IDs now
share a class-wide publication boundary so permanent deletion cannot expose an
unpublished 404. Unknown or ineligible principals are still rejected first.

Full `make check` passes, including 627 Python tests and the Rust quality/unit
checks. Relevant copied-native lifecycle, reference, read and coordinator suites
were run separately and pass. Evidence: `artifacts/acceptance/t044.json`; native
rules, explicit exclusions and reproduction: [Native lifecycle](../../docs/native-lifecycle.md).
History appending, storage integration and public dispatch remain T045/T046/T049.
Production writes remain disabled and full compatibility is not certified.

## T045 complete: native history and transaction attribution

Authorized history reads now preserve native property and relationship intervals,
content-copy history, source identities, exact values, nullable authors and current
property projections. Revision-bound pagination, publication checks, reference
redaction, row/byte bounds and timezone normalization protect those reads.

The native PostgreSQL rules append history in the same transaction as record edits.
OpenMIS verifies all 53 measured history rules before mutation validation and
preparation and does not add duplicate entries. The independent probe recorded 23
snapshots and removed its temporary records. It confirms no-op behavior, lexical
JSON changes, array/reference changes and the native retention of an existing
property's original author when another actor edits it.

Five native read groups pass, including exact comparison with the independent API
property history. The actual coordinator suite verifies one append for a changed
property, unchanged prior history, no extra append on replay/equal/stale requests,
blocked reads before publication, and complete history rollback after expiry or
changed-definition rejection. No prepared native transactions remain. Full
`make check` passes, including 627 Python tests and the Rust quality/unit checks.
Evidence: `artifacts/acceptance/t045.json`; representation and reproduction:
[Native history](../../docs/native-history.md).

History routes and their nullable-author wire mapping remain T049; history UI is
T113. Storage and full installation assessment remain T046/T047. Production writes
and full compatibility certification remain disabled.

## T046 complete: native storage and notifications

Explicit store/share bindings now resolve native UUIDs and stored relative locations
onto verified committed-root capabilities. Authorized DSS/AFS listings and downloads
use bounded descriptor-anchored filesystem access, native metadata/index rechecks,
publication barriers, revision-bound cursors and pinned inodes. Native private `.afs`
metadata is excluded while snapshots and trash retain their native visibility.
External, archive and pending references remain represented without false download
success. Path-info and message catalogs verify their database/cluster identities.

Dataset creation now coordinates the native creation notification with the main
record. Actual prepare/decision tests prove one message on commit/replay, no message
on abort, and no remaining native prepared transactions. The native message's Java
list encoding and process identity are preserved. Public dispatch must include
both participants.

Three layout groups, three auxiliary-catalog groups, filesystem safety tests and
a copied-native reader group pass. Four committed files match the frozen native
inventory; DSS/AFS listings match the independent API oracle. Tests also cover
authorization, stale/foreign cursors, hidden metadata, archive/pending references,
publication failure and replacement during a pinned download. Full `make check`
passes, including 627 Python tests. Evidence: `artifacts/acceptance/t046.json`;
[Native storage](../../docs/native-storage.md) describes scope and reproduction.

Complete assessment and actual Java mutator exclusion remain T047/T048; file
routes are T052. Production writes and full compatibility remain disabled.

## T047 complete: compatibility assessment

Manifest-based assessment now checks artifact/runtime/source provenance, adapter and
schema revisions, native database identities, nineteen catalog categories, required
services/behavior, residual materials and registered storage/share bindings. It
distinguishes incompatibility from missing evidence and provides specific remediation
without migrating or normalizing the installation. Unknown source commits remain
null; only contradictory verified source/build associations are rejected.

The bounded read-only catalog reader matches the original frozen installation and
preserves native sequence positions and prepared work. Generated internal trigger
numeric names are separated from behavior. Fifteen changed domain CHECK cast
expressions in the restored mutation-test copy remain an explicit structural
discrepancy requiring a separate profile. Native definitions are inspected for
required scripts, schemas/transformations, patterns, inheritance, generation and
multiplicity without executing arbitrary code. All registered stores must be bound.

Seven policy groups, five live catalog groups and four fixture-tool tests pass.
Full `make check` passes, including 631 Python tests. The candidate artifact/runtime
and storage observations are verified, but production acceptance receipts are absent:
its report remains incomplete with no certified capabilities. Synthetic positive
unit-test receipts are never published as release evidence.

Evidence: `artifacts/acceptance/t047.json`;
[Compatibility assessment](../../docs/compatibility-assessment.md) describes the
trust boundary, exclusions and reproduction. Verified handover is T048 and public
assessment routes are T051. Production writes remain disabled.


## T048 complete: persistent verified handover

The control store separates admission from existing ownership so accepted jobs can
finish while fresh requests are refused. Durable handovers preserve retry identities,
revision checks, operator notes, blocked attempts and verified reversals. Public
notes never satisfy a physical check. A local controller serializes against recovery,
retires complete isolated generations, fences SQL roles/sessions and rechecks every
configured participant before advancing the ownership epoch. Unknown mutation roles
and overlapping writable containers, including stopped containers, block transfer.

Settlement preserves prepared transactions, lagging consumers, native journals,
queues and file transfers. Completed OpenMIS journal receipts and before-images are
verified against immutable intents and decisions. Native QueuePersister inspection
uses the pinned header offsets: consumed command records can remain in an empty queue.
It neither deserializes commands nor deletes evidence. Fresh catalog assessment and
physical rechecks precede activation; entering or leaving a legacy turn invalidates
derived search state and advances publication versions atomically with ownership.

Three durable-state groups, three native-queue groups, five coordinator groups,
a physical interruption/reversal/bidirectional scenario, two existing fencing
controller regressions and three control-store checks pass. The physical scenario
also exercises the private operator CLI outside the checkout. The control fixture
is upgraded to schema 13. Full `make check` passes, including 631 Python tests.
Known read-only prepared transactions and a descriptor probe from interrupted test
runs were cleaned up without touching the native reference or prior recovery incidents.

Evidence: `artifacts/acceptance/t048.json`; [Handover](../../docs/handover.md) documents
configuration, trust boundaries and reproduction. Positive component receipts are
synthetic and confined to disposable fixtures. Actual Java-service roundtrip/C14/C15
story acceptance remains T054; public routes and screens remain T051/T053. The
candidate release profile does not certify production writes or full compatibility.


## T049 — native record, relation and history API

Completed the eleven entity/relation/history routes with authenticated native
reads, lossless property/history representation, strong ETags, bounded opaque
cross-replica cursors and explicit unsupported-query errors. Public mutations
validate transport/conditional identity and persist a typed queued operation.
Queued and admitted receipts share a stable tracking ID; cancellation, retries
and pruning retain their durable identity and current authorization checks.

The native worker decodes current native definitions and runs the existing
organization/research/relation/lifecycle writers through the coordinator. Dataset
creation includes the native message participant. Typed results are constructed
from the retained native transaction, verified after commit, and published only
when all participants resolve. Normal-generation result revisions match subsequent
GETs. Recovery retains original receipts and checks native contents without
reexecuting business SQL. Historical receipt revisions can become stale.

Control migrations 14–16 add shared read cursors, queued receipt scope and immutable
native receipt authorization evidence. Pending status is visible through a
Boolean-only authorization path which cannot expose unpublished records. Deleted
spaces/projects retain their scope; trashed records and removed-relation endpoints
receive fresh visibility checks. HTTP retry lookup precedes native target reads,
including after the target disappears.

Validation: full `make check` passed (636 Python tests, five integration tests
intentionally deselected there); all five authenticated HTTP groups passed; the
native dispatcher scenario passed across all five record kinds, relations,
notifications, lifecycle, replay, locked preconditions and receipt visibility.
Four job groups, the cursor group, the native organization/research/lifecycle
regression and all five coordinator groups passed. The lifecycle regression
harness now handles bounded pre-admission NOWAIT contention; its interrupted
fixture was restored through the actual worker and recorded separately.

See [native-record-api.md](../../docs/native-record-api.md),
[t049.json](../../artifacts/acceptance/t049.json), and
[t049-test-cleanup.json](../../artifacts/acceptance/t049-test-cleanup.json).
Default executable writes remain gated. Unsupported rename, restore relocation,
physical archive, non-container dataset creation and query options remain explicit
exclusions to evaluate in T054. This is component evidence, not full compatibility.
T050 metadata-definition routes are next.

## T050 completed native definition routes

Seven authenticated read-only routes expose native entity types, property definitions,
vocabularies and terms. They preserve native ordering, required/editable flags, exact
metadata and behavior descriptors, while withholding internal definitions and executable
script bodies. All reads use current native permissions, publication barriers, bounded
materialization and durable cursors bound to the principal, query and revision.

Six actual authenticated HTTP groups pass, including cross-replica paging, hidden and
missing definitions, invalid requests, stale cursors and unsettled publication. Native
assignment expectations come from independent database reads. `make check` passed with
641 Python tests (five integration tests deselected) plus the Rust, UI, lint, formatting
and type checks. [Native definitions](../../docs/native-definitions.md) documents the
behavior; `artifacts/acceptance/t050.json` records evidence. Production writes remain
disabled, and this result does not certify complete native compatibility.

## T051 completed public compatibility management

Five administrator-only routes expose immutable assessments and the existing durable
handover controller's state. Public handover actions and their operation receipts
commit atomically in the control database. Replays work during a legacy turn and
before stale preconditions or unavailable collectors are consulted. Evidence remains
unverified notes; advance only requests local operator work, and abort keeps admission
closed. Epoch-zero assessment receipts cannot acquire native participants. Public
handover creation requires local initial-generation enrollment.

Eight actual authenticated HTTP groups pass, including three fresh native catalog
reads, missing acceptance/storage evidence, replica replay, stale revisions, access
barriers, rollback and immutable control identities. Non-SQL observations are fixture
inputs; they do not certify host collection or a Java handover. Control (three groups),
handover (three) and native dispatch (one) regressions pass. `make check` passes with
641 Python tests, five integration tests deselected, and all Rust/UI/static checks.
[Management API](../../docs/management-api.md) documents collector assembly and the
explicit default exclusion: assessment creation is not advertised without a registered
local collector. `artifacts/acceptance/t051.json` records evidence. Native writes remain
disabled in the default executable; full compatibility remains uncertified.

## T052 completed existing dataset-file HTTP reads

Two authorized routes expose the native bounded file inventory and pinned byte streams.
Opaque file references retain full Unicode logical paths across replicas. Pages expose
native directory flags, nullable unknown sizes and explicit dataset storage availability;
private physical roots and AFS metadata remain hidden. Downloads support single ranges,
strong conditional range checks and verified whole-file hashes. Session/native access
and publication checks repeat between chunks. Stream slots last until body completion
or drop; replacement preserves the pinned inode, while in-place changes fail the stream.

Ten actual authenticated HTTP groups pass, including the copied DSS/AFS bytes, exact
ranges/hashes, long filenames, empty files, cross-replica cursors, stream capacity,
replacement, in-place changes and session revocation. Both existing native-file regression
groups pass. `make check` passes with 645 Python tests (five integration tests deselected)
and all Rust/UI/static checks. The new storage DTO was added to the typed-roundtrip
registry after its missing registration was detected. Evidence is in
`artifacts/acceptance/t052.json`; [file API behavior](../../docs/dataset-file-api.md)
documents deployment assembly and remaining throughput qualification. Default executable
capabilities include these routes only when explicit verified storage services are attached.
Full native interoperability and write admission remain subject to later acceptance.

## T053 completed compatibility and handover guidance

The shared WASM UI now displays registered local assessment profiles, actual findings,
remediation and certified capabilities. Handover views show recorded checks, blockers,
operator steps and verified transition state. Completed management requests do not imply
writer activation. Notes cannot satisfy verification checks; abort keeps writes closed.
Uncertain replies retain the exact idempotency key, revision and payload for explicit
retry, while known rejections preserve form text. Session guards discard late replies.

Eight actual Chromium browser groups pass, covering the four existing foundation cases
and four management cases, including keyboard navigation and 200% zoom. WASM Clippy,
native UI tests and full `make check` pass (647 Python cases, 9 integration cases
deselected). Captured incomplete/blocked/active screens were inspected. Browser replies
are controlled API fixtures, not a native compatibility claim. See
[UI documentation](../../docs/ui.md) and `artifacts/acceptance/t053.json`. T054 still
requires actual native roundtrip acceptance before advertising the US1 core slice.

## T054 partial implementation and native history fix

A physical PostgreSQL copy preserves the pinned catalog. Actual Rust read services
match 21 native records, 56 history intervals, definitions, relationships and four
dataset files. Read-only preservation checks cover 68 native tables and 60 sequences.
Actual Rust mutations created seven records across all five kinds, updated values,
linked/unlinked, trashed/restored and replayed an acknowledged request without duplication.
Seven denied operations preserved their observed state. The controller removed the Rust
workers and fenced their role in all three native databases; the held-descriptor probe
could no longer write. Java then read all 28 records with matching properties, attribution,
relations and history.

The next native edit exposed an upstream `NullPointerException` when a nullable string
array enters history. A separate Java-only create/update/read sequence reproduces the
failure, while the Java current-property read succeeds. Rust reads the native edits and
all 104 intervals, but the required native history comparison cannot complete. The
[diagnostic](../../docs/openbis-7.0.0-null-array-history.md) links the executed probe,
native replies, database history rows and pinned server bytecode. Requirements and the
reference artifact remain unchanged; T054 is unchecked and later phases have not begun.

Explicit core-record qualification scope now prevents a partial profile from standing
in for full C01–C16 certification. It still requires all seven scoped acceptance receipts;
none has been issued. Durable activation checks retain scope and certified capabilities.
The public story runner, remaining authorization/unsupported and handover cases, and
repeated full cycles remain unfinished. The fixture's controlled generation setup does
not claim a successful product-controller activation. `artifacts/acceptance/us1.json`
records the blocked state and evidence, not a pass.

The implementation turn's `make check` passed: all registered Rust/static checks and 656 Python tests, with
nine integration tests deselected. The actual physical-handover regression also passed,
including the new durable scope assertions. This validation does not replace the blocked
US1 native interoperability gate.

The user subsequently authorized fixing openBIS itself. The local patch replaces one
private array-conversion method, retaining null elements and the original non-null
converters. Its JAR is reproducible and has a distinct recorded SHA-256. It is installed
in both AS/DSS library copies of the cycle fixture; original artifacts and the original
reference instance are preserved. Installation preserved schemas, stored history and
dataset bytes. All 18 public-binding regression checks and native API probes for string,
integer, real and timestamp arrays pass. The previously failing object history matches
Rust, and a complete native capture succeeds.

The explicit patched candidate retains empty acceptance receipts. At the end of the
patch-only turn, differential history still differed on ten relationships referencing
purged probe objects; the subsequent T054 work below resolves that presentation difference.
The remaining public scenario executors, full case matrices and repeated cycles remain
unfinished. T054 stays unchecked. See the
[patch manifest](../../fixtures/manifests/openbis-7.0.0-null-array-history.json) and
[resolution](../../docs/openbis-7.0.0-null-array-history.md).

Post-patch `make check` passed with 657 Python tests and all registered Rust/static
checks, including nine assessment groups. Native workers are healthy and no prepared
native transactions remain. Verification is recorded in
`artifacts/acceptance/openbis-null-array-history-patch.json`; this receipt certifies the
specific local bug fix, not completion of T054 or full compatibility.

## T054 public read-only and nullable-array scenarios

The public C01 runner now compares fresh native API observations with the actual Rust
read services and production catalog collector. It verifies the installed AS/DSS
patched JAR copies, DSS/AFS artifacts, running image identities and worker start times.
All five record kinds, definitions, properties, placements, relationships, history,
file content and availability match. The Rust read/assessment window preserves native
tables, sequences, history, committed files and all three schemas. The binary embeds
its helpers and selected candidate and runs from an unrelated working directory.

The additional `nullable-array-history` public roundtrip case passes for string,
integer, real and timestamp arrays containing null elements, comparing initial/current
values and closed/live history after native updates. Native APIs remove the probe
objects. The read-only command rejects this mutating scenario. These are case passes,
not qualification of all US1 operations.

Collection intervals referring to purged samples remain visible in OpenMIS. Their
absence from the native API is accepted only when exact independent SQL evidence
accounts for every retained interval, including author and microsecond timestamps.
Regression tests reject missing, duplicate and altered intervals. JSON comparison
evidence also retains exact numeric precision while remaining serializable.

The compiled adapter revision is recorded instead of inferred from a mutable source
checkout. The candidate now names the current adapter revision and still has no
acceptance receipts. C01 requires a matching candidate whose only incomplete issues
are the outstanding acceptance evidence; it does not manufacture its own qualification.
Fixture readers now receive the inspected project-authorization switch explicitly.
Unqualified per-user patterns and disabled authorization enforcement fail before
the scenario runs.

The full US1 suite reports **2 passed / 7 failed**. The unfinished public authorization,
unsupported-profile, mutation, repeated-roundtrip and handover executors account for
the failures. The non-parallel T054 gate remains unmet, so T055 and later phases have
not begun. The regular local check suite passes; that does not replace this story gate.
The final local check includes **687 passing Python tests** (nine integration tests
deselected) and the registered Rust/static checks. Both implemented native scenarios
were rerun successfully after the final changes. Native workers are healthy, only
the legacy generation retains application login privileges, and no native prepared
transactions remain. The measured summary is in
`artifacts/acceptance/t054-public-verified/summary.json`.
Commands and precise evidence scope are documented in
[native compatibility scenarios](../../docs/native-compatibility-scenarios.md).

## T054 completed native core-record qualification

The incomplete status above is historical. The missing public scenario executors
are now implemented. One complete run passed **9 story groups / 30 native cases**,
with zero failures, ignored tests or filtered tests. It ran against a fresh physical
copy of the seeded native installation, with the exact patched AS/DSS libraries,
pinned runtimes and one compiled worker throughout. The original upstream fixture
and release tarball remain intact. Evidence is archived under
`artifacts/acceptance/t054-final/`; its inventories retain the original case reports,
before/after measurements, helper sources and file digests.

The passing run covers all five record kinds, definitions, values, relations,
history, existing file content/availability, all four nullable-array kinds, durable
mutations, denied operations and idempotent retry. Two complete Java → Rust → Java →
Rust cycles observe native edits and preserve untouched research state. Authorization
covers instance/space/project/shared access, revocation, disabled identities,
inaccessible reference properties, protected metadata and rejected record writes.
Eight unsupported-installation cases reject admission without migrating the source.

Handover evidence includes both directions, eight interruption/reversal cases and
seven unresolved-work/fence failures. Real processes exercise retained SQL sessions,
held file descriptors, schedules, dropboxes and external ingestion. Pending journals,
messages, transfers and prepared transactions remain intact when activation blocks.
The fixture setup exposes unqualified transitions only through an explicit fixture
path; its reports carry no certified capabilities, and the ordinary path rejects
the empty candidate. Separate fault evidence proves mismatched artifacts still block
that fixture path.

Native comparisons exposed and fixed three implementation issues: project-visible
records must redact inaccessible property references; managed entity types remain
readable under native policy while their write protection remains enforced; and
sequence privilege checks must guard non-sequence relations with a SQL `CASE`.
The fixture launcher also archives stale PID files only after verifying that the
retired container is absent. Fresh setup now provisions restricted readers, explicit
control/generation bindings and native XML/nullable-array values. Preparation was
repeated under a different root and container mount containing spaces and Unicode.
Runtime handover tests execute serially so unrelated container changes cannot invalidate
the complete mutator inventory.

The seven actual US1 receipts produce a separate
[core-record profile](../../artifacts/acceptance/t054-final/core-records-profile.json).
The embedded candidate retains empty acceptance receipts. A subsequent run with the
exact archived worker passed the **ordinary controller activation path in both
directions**, with `candidate_fixture: false`, compatible assessment and only
`native.records` certified. See the
[qualified handover evidence](../../artifacts/acceptance/t054-qualified-handover/summary.json).
No fabricated receipt or fixture exception supplies this qualification.

Final `make check` passed: formatting, lint, type/architecture checks, **108 Rust tests**
and **701 Python tests**. Nine Python integration tests are excluded from that unit
command; the separate native story suite above supplies T054's integration gate.
Both modified fixtures finish with healthy AS/DSS/AFS workers, exactly one active
legacy application login role, no active Rust application role and no prepared
transactions. The fresh fixture is at legacy generation 48; the development fixture
is at legacy generation 55.

[us1.json](../../artifacts/acceptance/us1.json) records the current result and its
scope. T054 is checked, bringing completion to **54/150**. Metadata mutations,
governance/processes, file writes, complete clients/SDKs, production server dispatch
and full product qualification remain later tasks. Earlier failed/partial evidence
is preserved under `artifacts/acceptance/t054-resume-original/` and its original
execution directories. No checklist review markers or extension hooks were changed.

## T055–T057 US2 tests defined before implementation

The preparation suite contains 18 cases for independent source inventory, export
reconciliation, missing definitions/members/behaviors, ancestry, units, multiplicity,
references, schema validation and the upstream `tmp` path exclusion. Six registered
Rust scenario groups cover G01–G14, raw-bundle bypass, candidate/resource revisions,
atomic native activation and an independent provider. Two registered browser scenarios
cover supplied catalog use, every workflow node binding, proposal export, terminology
and input retention. Missing prerequisites/executors fail rather than skip.

The initial Python run reports 18 errors because preparation modules do not yet exist.
The Rust targets compile; execution reports six governance failures and two UI failures
because the scenario implementations are not yet available. These are the intended
initial failing tests, not US2 acceptance passes. Their measured logs are in
`artifacts/acceptance/t055-t057/`. T058 onward owns the corresponding implementation.
No native write or external review submission occurred during these initial runs.

## T058 independent BAM inventory and strict upstream export

The v0.20.0 Git tag resolves to the required commit; the source archive, upstream
lockfile and both licenses are recorded in `references/bam/sources.lock.json`.
An isolated uv environment installed the exact upstream lock. The adapter takes
explicit source, executable, export and scratch paths, rejects the upstream
`tmp`-component hazard before execution, and retains bounded failure diagnostics.

The independent AST inventory reads 28 source files without importing model code.
It resolves imported/re-exported ancestors, checks namespace identities and cycles,
and accounts for every constructor. Its 220 object, 2 collection, 25 dataset and
185 vocabulary definitions, 2,141 declared assignments and 5,590 terms reconcile
with the actual export's 247 entity types, 185 vocabularies, **4,526 effective
assignments** and 5,590 terms. Runtime values agree with declared fields and
inspected upstream defaults. No symbols or class failures were omitted.

The targeted preparation checks pass **24 tests**, including source execution
avoidance, omitted/extra symbols, altered defaults, inheritance, redirection,
partial exporter success, explicit roots and spaces/Unicode. Ruff and strict mypy
pass. Normalization cases remain pending T059; governance/UI scenarios remain
pending their implementations. The measured source/export receipt is
`fixtures/manifests/bam-v0.json`; it makes no native behavior or catalog qualification
claim. The original source and raw export are retained locally.

## T059 declarative normalization and installed CLI

The full pinned BAM source exports and normalizes to 247 entity types, 1,447
properties, 4,526 effective assignments, 185 vocabularies, 5,590 terms and one
required behavior. Source mappings, inheritance, units and inactive annotations
are preserved. The contract now permits empty vocabulary term labels observed
in the pinned source; property labels remain nonempty. The packaged schema and
both generated Rust representations share the authoritative contract.

The CLI uses explicit input/output/scratch paths and emits no bundle for a failed
export or schema check. Its installed wheel, run from an unrelated directory,
produced the exact same bundle bytes as the workspace CLI. The Rust boundary
validated and parsed the full 23 MiB bundle. `make check` passed (110 Rust tests,
740 Python tests; nine external Python integration tests deselected).
Evidence: [T059 receipt](../../artifacts/acceptance/t059/summary.json).

Seven institutional vocabularies are intentionally excluded upstream; their
references remain unresolved pending authoritative definitions. Preparation is
not semantic activation approval. Native behavior verification is T060. The
Cargo.lock change produces a new adapter build identity; archived T054 core
qualification remains evidence for its original binary, not the current build.

## T060 native BAM date-range behavior

The shipped `DEFAULT_EXPERIMENT.date_range_validation` source was located in the
original core-plugins archive and matched byte-for-byte to the installed script.
The patched native API evaluated the stored rule on 14 timestamp scenarios in
both create/update mode (28 observations), including missing/equal dates, offsets,
leap day, year boundaries and reversed ranges. Rust matches every outcome.
The native record validator also passed a read-only integration test against a
real type carrying that script. Rule name, source bytes/digest, script/plugin kind,
entity kind, availability and scalar timestamp assignments are all checked.
Unknown or changed code remains blocked; OpenMIS never executes supplied scripts.

`make check` passed (113 Rust tests, 740 Python tests) and the separate native
validator integration test passed. See [rule evidence](../../fixtures/manifests/bam-v0-behaviors.json).
The isolated physical-copy fixture explicitly allows `fixture_admin` plugin
evaluation; only its AS worker was restarted. Synthetic probe entities remain
for evidence. No metadata activation/source-review qualification is implied.

Reproduce with `tools/bam_native_behavior.py` using explicit absolute fixture,
profile, patch-manifest, case and fresh output paths. Its optional
`--prepare-fixture` only configures the marked physical-copy fixture's current
Java writer; normal deployments are rejected. The original source archive and
installed AS/DSS/AFS identities are checked before/after observations.

## T061–T062 semantic validation and independent provider

Pure domain validation now checks canonical namespace collisions, exact dependency
identity/digests and cycles, all references, source/normalized counts and mappings,
C3 ancestry, declared/inherited/overridden assignments, multiplicity, required
capabilities and verified behavior. Source truth and target support are injected
application-owned evidence ports; caller metadata never supplies approval. Unit
syntax support is registered explicitly rather than assumed to be BAM/Pint.

Eight shared-boundary test groups pass, including the independent declarative
quality provider. The full BAM source graph was checked against its independent
AST inventory: unresolved institutional vocabularies fail, and a controlled test
resolver allows the graph check to complete. This is not native model activation
or an authoritative supply of institutional vocabulary terms.

The second provider has original JSON source, a reproducible digest-pinned source
archive, a contract-valid bundle, and separate trusted fixture review policies.
Its baseline and maintainer authority are distinct from BAM. Fixture reviewers
are synthetic; actual catalog/review service execution remains T063–T079.
`make check` passed (121 Rust tests, 742 Python tests), plus the separate full
BAM graph test. Receipts: [T061](../../artifacts/acceptance/t061/summary.json),
[T062](../../artifacts/acceptance/t062/summary.json).

T063's planned migration filename has been advanced to `0019_metadata_governance.sql`:
versions 0001–0018 already exist. Applied migration bytes and numbers are preserved.

## T063 completed supplied catalog storage

Trusted local distribution manifests now bind source identity, exact bundle digest and
review-authority policy. Anchored resource loading rejects traversal, symlinks, altered
artifacts and fixture policies in production. Migration 0019 stores immutable authority,
manifest and release snapshots atomically with bounded definition retrieval and keyset
listing. Repeated identical installation succeeds; conflicting content or policy rolls
back. Catalog inspection does not activate native definitions or claim compatibility.
Preserved native definitions remain separate from supplied baselines.

The isolated governance PostgreSQL fixture passed the storage test, including owner-side
immutable triggers and runtime privileges; the native schema stayed unchanged. Three
loader tests pass, and full `make check` passed (124 Rust tests, 742 Python tests).
Evidence: `artifacts/acceptance/t063/summary.json`. Native activation and HTTP/UI wiring
remain in their later tasks; the historical T054 profile has not been requalified.

## T064 completed workflow composition rules

Pure domain process definitions now validate bounded acyclic workflows, unique node IDs,
explicit inputs/outputs/property bindings and exact catalog pins. Indexed resolution
retains source assignments and their constraints; a process may require an existing
optional field, but cannot create definitions or weaken mandatory source properties.
Empty bindings are explicit, ambiguous identities fail, and pending proposal references
remain preview-only. A published logical data model resolves its immutable process revision
and metadata releases without an execution engine.

Six independent domain/contract test groups and targeted Clippy pass. Evidence:
`artifacts/acceptance/t064/summary.json`. Durable storage is T065; routes/UI remain later tasks.

## T065 completed durable process revisions

Draft creation/update/publication now stores immutable history and a durable operation
receipt in one transaction. Locked revision checks reject concurrent edits; an identical
retry returns its original result. Publishing creates an immutable revision, while editing
a published process creates a new draft retaining the previous published revision.
Migrations 0020–0021 enforce immutable history, monotonic current revisions and valid
current-revision references. Current and historical workspace access is checked separately.

The bounded service uses an injected native workspace-access adapter. An explicit authorized
proposal-preview port permits pending additions in draft bindings; its default rejects
unknown proposals, and publication always resolves approved catalog storage. The controlled
preview fixture proves a proposed new field can be bound without becoming active. Actual
persistent proposal lookup is connected by T066, and public routes remain T072.

The isolated PostgreSQL test passes retries, competing edits, history, denied writes,
unknown proposal rejection, draft-only field additions and immutable SQL guards. The catalog
regression also passes on migrations 0019–0021. Both preserve native schema and ownership.
Full `make check` passed: 130 Rust tests, 742 Python tests. Evidence:
`artifacts/acceptance/t065/summary.json`. Browser and complete US2 acceptance remain T079.

## T066 completed inactive proposal versions and source lineage

Proposal drafts now have durable create/update receipts and immutable resource-revision
audit snapshots. Candidate identity is computed from canonical bundle content and sorted
exact base identities; title/rationale edits change only the resource revision. Content
or base changes invalidate prior review state. Review facts have separate typed audit
fields; authoritative verification is T067. Local draft editing cannot establish approval.

Migration 0022 indexes immutable catalog definition ownership and preserves every derived
source obligation, including overlapping native codes and prior proposal lineage. Package
renaming and base replacement do not discard those obligations. The authorized persisted
proposal reader now implements the process preview port; candidates remain inactive and
are never imported into the supplied catalog by editing a proposal.

Four domain tests and real PostgreSQL proposal, catalog and process regression groups pass.
The full prepared BAM artifact also passes catalog-to-proposal-to-readback testing, retaining
247 types, 1,447 properties, 4,526 assignments, 185 vocabularies, 5,590 terms and one behavior.
It remains a draft with no approval or native activation. This large-artifact test took
37.74 seconds in the development build; it is not a production performance qualification.
Proposal control receipts allow a bounded 64 MiB candidate plus its envelope, while existing
management actions retain their smaller limits. Public proposal transport limits and receipt
visibility are connected with T073.

Full `make check` passed: 134 Rust tests and 742 Python tests. Evidence:
`artifacts/acceptance/t066/summary.json`. The separate governance control fixture now uses
migrations through 0022; native schema and ownership remain unchanged.

## T067 completed source-authority verification

Explicit, strict operator policies bind source repositories, numeric repository IDs,
API origins, review artifact paths, merge requirements, freshness and policy revisions.
Production rejects fixture policies and API origin substitution. The read-only GitHub
adapter checks actual repository/reviewer identities, current write permission, exact
reviewed candidate/base artifacts, dismissed/superseded reviews, and merge contents.
It bounds response sizes, pages and deadlines and rejects redirects and unavailable
verification. Every inherited source authority must be covered.

Review checks accept references only and append immutable resource revisions with
permanent operation receipts (migration 0023). Candidate identity does not change
when evidence is recorded. Replays return historical receipts; fresh activation
requires fresh source verification. Outages do not modify approved catalog content,
published processes or historical proposal approvals.

Controlled source protocol cases and real PostgreSQL checks cover exact artifact
identity, permission revocation, provider failure, strict inputs, multiple authorities,
stale candidate/resource revisions, audit access and idempotent retries. Full `make
check` passed: 139 Rust tests and 742 Python tests. Evidence:
`artifacts/acceptance/t067/summary.json`. These fixtures are not real maintainer
approvals; native metadata activation and full US2 acceptance remain later tasks.

## T068 completed offline source contribution export

Authorized proposal exports now include the exact full declarative candidate, its
computed digest/base identities, source-policy artifact paths and submission instructions
for every inherited authority. Stable definition identities make array insertions distinct
from changes to following definitions; separate entries retain order changes. Diffs
include exact before/after fields and blocking removal concerns. Base artifact hashes,
source lineage and candidate identity are checked before export. No source code runs
and no messages or pull requests are sent. Upstream native source-code contributions
remain part of each source repository's workflow; the exported ModelBundle and identity
sidecar provide the exact review artifacts verified by T067.

The read-only service rechecks authorization and proposal revision and bounds artifact
size, traversal, output and concurrent CPU work. Native impact is explicitly unassessed
until T069. Three export test groups and the real PostgreSQL service regression pass.
The full prepared BAM catalog/proposal/export path retains all definitions and produces
a single equivalent-base diff; the combined development test took 65.43 seconds, not
a performance qualification. Full `make check` passed: 142 Rust tests and 742 Python
tests. Evidence: `artifacts/acceptance/t068/summary.json`.

## T069 completed: approved-source native impact previews

The preview service now resolves immutable supplied catalog releases or freshly
reverified approved proposals. Candidate identity, current source ownership,
repository policy and local native administration permission remain separate gates.
The registered technical policy runs shared bundle validation and explicit provider
projection. Requests accept no raw bundle or local approval flag.

Read-only native inspection uses repeatable-read snapshots, publication barriers,
current native administrator grants, bounded buffers and query deadlines. It
fingerprints native definition tables and counts existing records, including trash,
set-valued properties and external-storage vocabulary references. Preview rules
reject missing mandatory values, incompatible datatype/reference changes, scalar
uniqueness conflicts, internally managed changes and referenced removals. Unknown
behavior changes remain explicit blockers. Unspecified ordering/flags preserve
existing native values. Equivalent reapplication is reported as a no-op.

Migration 0024 persists immutable source-bound previews, target projections, impact
observations, expiry and permanent operation receipts. Managed deletion scope comes
only from prior published activation scope; creating a preview cannot activate it.
Retries, reconnects, expired reads, stale revisions, changed idempotency payloads
and denied access are covered against the isolated governance PostgreSQL fixture.
The approved-source regression also passes, including review outages and revoked or
stale approvals. Native schemas and ownership remain unchanged.

The independent native API oracle in
`artifacts/acceptance/t069-native-impact ü/observations.json` observes three synthetic
records, two with the integer property and one without it. Actual read-only adapter
checks find the missing required value, both uniqueness conflicts, referenced
vocabulary/assignment removals and an unreferenced term that can be removed. Current
native observer permission and failed publication completion both deny results.
See `fixtures/manifests/openbis-7.0.0-metadata-defaults.json` for measured creation
ordering/defaults and the retained oracle identity.

All 11,996 BAM targets pass full projection/semantic checks. A separate actual-native
preview completes and correctly blocks on all seven missing institutional vocabulary
definitions; no production terms or source approvals were invented. Its development
run took 5.83 seconds, including parsing/projection, not a performance qualification.
Native tests use controlled publication ports; actual governance publication,
handover and native activation acceptance remain T070–T079.

Full `make check` passed: 150 Rust tests and 742 Python tests. Subsequent targeted
native, PostgreSQL and Clippy checks pass after the final reference-counting and
retry assertions. Evidence: `artifacts/acceptance/t069/summary.json`.

## T070 completed: atomic metadata activation and provenance

The native writer now applies the verified type/property/assignment/vocabulary/term
slice using locked, transaction-bound plans and native sequence allocation. Independent
Java API measurements determine defaults, assignment ordering, timestamps, attribution
and deletion events. Unsupported uniqueness changes, official-term demotion, unknown
behavior and protected metadata remain blockers. Equivalent reapplication consumes no
identifiers and changes no native metadata. Rollback preserves definitions; consumed
PostgreSQL sequence values are intentionally not rolled back.

Activation accepts only a durable approved-source preview. It repeats source authority,
candidate/base, semantic, native revision, impact and administrator checks. Migration
0025 retains immutable intent/result evidence. After native preparation, the control
decision checks source head, managed scope, preview expiry and review freshness again;
invalidated evidence results in a durable abort. Recovery after a commit decision
honors that decision without requiring an external review source to remain online.

Publication atomically stores reviewed catalog content, exact source provenance,
application history, activation scope and the completed operation receipt. Read barriers
remain held across a failed publication transaction. Reviewed releases retain inherited
authority-to-repository bindings, allow source-declared version reuse, and preserve the
first immutable origin when identical content is reapplied. New reviewed activations
still require fresh approval; supplied baselines work offline.

The isolated native-copy writer test and four real prepared-transaction activation
tests pass with a restricted runtime writer and separate non-login schema owner.
They cover malformed projections, permission/lock rejection, no-op/retry behavior,
source failure after SQL, changed proposals after preparation, expired review facts,
publication failure and recovery without duplicate writes. The original reference
remains Java-owned; no OpenMIS SQL writes or handover were performed there. Lifecycle
measurements are recorded in `fixtures/manifests/openbis-7.0.0-metadata-lifecycle.json`.

Full `make check` passed: 155 Rust tests and 742 Python tests. The durable preview and
proposal regressions pass against PostgreSQL. All 11,996 BAM targets pass the full
semantic/projection regression, and an actual native preview still reports all seven
missing institutional vocabulary blockers. Evidence: `artifacts/acceptance/t070/summary.json`.
Public routes remain T071; full Java handover/G01–G14 acceptance and production metadata
qualification remain T079 and later profile gates.

## T071 completed: catalog and model HTTP API

All nine catalog/model routes now support authenticated browsing, complete prepared
bundle inspection/export, approved-source previews, queued activation and application
history. Trusted assembly explicitly registers the read/preview services and activation
dispatcher. API replicas do not receive native writer credentials. An authorized
administrator can obtain the current native fingerprint from capabilities for the first
preview. Conditional activation binds the stored preview ETag and exact source/native
revisions. Unsupported raw bundles and local approval fields are rejected.

Migration 0026 adds stored capability/model-ID projections and a history index. Catalog
pages remain small without decoding entire bundles. Reads enforce current native
definition access, publication barriers, response-size/deadline/concurrency budgets,
and principal/query/publication-bound cursors. Oversized artifacts are rejected in
PostgreSQL before their contents enter response buffers. Full artifacts are parsed and
encoded outside interactive async workers. Model application history orders immutable
facts by decision time and ID; installed-model exports use the last published release.

HTTP integration uses actual sessions, native permissions, durable queues and the native
activation dispatcher in separate fixture database copies. Both HTTP tests pass, including
raw-bundle/approval bypass rejection, conditional/idempotent requests, permission revocation,
fresh source checks and offline reviewed-catalog browsing. The catalog/history paging test
passes, including cross-principal/filter rejection, publication invalidation and no-op
application history. All four T070 activation regression cases still pass.

The full pinned BAM catalog test returns the entire prepared bundle without omissions or
native activation; its final development run took 17.97 seconds including fixture setup,
installation and validation, not a performance qualification. Full `make check` passed:
155 Rust tests and 742 Python tests. Final targeted API/full-BAM and Clippy checks pass
after the pre-transfer size guard. Evidence: `artifacts/acceptance/t071/summary.json`.
Ordinary startup still requires later catalog/configuration and profile gates; no production
metadata compatibility profile or completed browser/G01–G14 acceptance is claimed.


## T072 completed: process HTTP API and workspace authorization

The six process routes now support authenticated list/create/get/update/revision/publish
operations through an injected application interface. Strict DTOs reject metadata bundles
and local approval fields in workflow configuration. Mutations use durable receipts,
idempotency keys, strong conditional resource revisions and shared cookie CSRF protection.
Publication preserves immutable history and blocks pending proposal references. Edits to
published workflows create drafts retaining the previous published revision.

Canonical authorization now uses native technical workspace scopes rather than public
space codes/project permanent IDs. A regression reproduced the original scoped-writer
failure before the fix. Current and historical workspace permissions govern retained
revisions and operation results, including after moves and permission revocation. A shared
publication snapshot is checked under the installation lock before committing process
mutations, closing the permission/placement change window after service validation.

Pagination reads small head/workspace projections before authorized workflow documents.
It binds cursors to principal/query/publication revision, rechecks visible workspaces,
limits candidate scanning to 1,024 and page bytes to 8 MiB, and exposes a continuation only
when another visible item exists. Pending native access publication blocks disclosure.
No migration beyond 0026 is needed; process publication versions update atomically with
revision history and receipts.

Seven real PostgreSQL/session HTTP tests pass, including native space/project grants,
publication/history, retries, stale changes, strict payloads, CSRF, pending proposals,
workspace moves, cursor isolation, hidden-record scan exhaustion and a forced access
change before commit with no partial receipt or workflow. The existing durable process,
two model HTTP and catalog/history regression tests pass. Workflow changes leave native
metadata unchanged. Full `make check` passed: 155 Rust tests and 742 Python tests.
Evidence: `artifacts/acceptance/t072/summary.json`. Browser and G01–G14 acceptance remain
T079; this checkpoint does not certify production metadata compatibility.


## T073 completed: proposal HTTP API and full-artifact transport

The six proposal routes now expose strict draft creation/editing, authorized listing,
immutable audit revision selection, offline review-package download and source-review
checks. Trusted assembly binds the proposal service and source verifier; clients submit
only evidence references and exact candidate identity for review. Actual source observations
set review state. Unavailable source evidence cannot approve a candidate, while historical
review facts remain inspectable. Local writer/administrator permissions govern authorship,
not source approval. Package export sends nothing externally.

Proposal resource revisions and exact candidate revisions remain distinct. Conditional
requests, permanent retries, current author permissions, inherited source authority and
immutable history are retained through HTTP. Proposal/access publication revisions bind
cursors and guard control commits under the installation lock. Editing a prepared
activation's proposal remains possible, and the coordinator's regression confirms that
the outdated activation aborts before commit.

Complete candidates require larger bounded transport than ordinary records. Proposal
pages/details allow 72 MiB; review packages allow 192 MiB. Registered proposal operation
receipts/pages allow 76 MiB, with a separate 192 MiB logical-row inspection bound for
retained request/result content. Large JSON decoding and receipt encoding use bounded
blocking workers. Session/provider/native access and initiating-principal/administrator
scope are checked again after encoding. Boolean status checks allow only their own access
barrier and preserve canonical publication checks. No new control migration is required.

Five isolated PostgreSQL/session proposal HTTP tests pass, covering strict inputs,
authorship, source checks/outages, exact candidate changes, audit/history, paging, access
revocation, administrator demotion during encoding, commit races and receipt barriers.
The seven process HTTP, two model HTTP, four activation and original durable-proposal
regressions pass. The full catalog test still preserves the pinned BAM artifact. The
full BAM HTTP test creates, polls, lists, reads and exports the complete pinned BAM
bundle (14,724,170 bytes in compact source JSON), preserving all definitions with zero
native metadata changes or source checks during export. Its
final development run took 143.76 seconds across the entire scenario; this is functional
evidence, not a latency or memory qualification.

Full `make check` passed: 155 Rust tests and 742 Python tests. Final targeted API checks
also pass. Evidence: `artifacts/acceptance/t073/summary.json`. Browser/G01–G14 acceptance
remains T079 and performance qualification remains later work.


## T074 completed: supplied metadata-model discovery and inspection

The shared web UI now has capability-gated catalog and immutable release routes. Catalog
cards show provider, source repository/revision, version, generation, maintainer authority,
approval basis and availability. Inspection requires no native activation or package
preparation step. The UI distinguishes metadata models from process definitions and their
combined data models, and does not infer native compatibility from catalog availability.

A small presentation index refers into one shared immutable artifact. Types, properties,
assignments, vocabularies, terms and behaviors are searchable, with 25 rendered rows per
page and exact typed links between definitions. Readable fields and complete on-demand
JSON preserve source metadata, translations, ancestry, constraints and null/empty values.
Missing referenced definitions are explicit. Source text is escaped and only credential-free
HTTPS repository URLs become links. Access failures clear displayed data, and session
invalidation rejects late replies.

Catalog release transport has an operation-owned 64 MiB streamed response limit and
60-second network deadline; ordinary responses remain 8 MiB/15 seconds. Both declared
length and actual streamed bytes are bounded. The full pinned BAM artifact loads and all
11,996 normalized definitions remain accessible, including the final vocabulary term and
an explicitly missing institutional vocabulary.

The initial browser test failed on the absent navigation. Final validation passed 12 actual
WASM/Chromium browser cases, including four catalog cases, full BAM, endpoint relocation,
paging, keyboard/200% zoom, empty/error states, denied access, late logout replies, unsafe
source text/URLs and declared/streamed oversized responses. Full `make check` passed
159 Rust tests and 742 Python tests; WASM Clippy and asset relocation checks passed.
Evidence: `artifacts/acceptance/t074/summary.json`. These controlled HTTP browser fixtures
are not native metadata activation or performance qualification; T079 remains outstanding.


## T075 completed: data-model editor and immutable process revisions

The shared web UI now lists data models and edits process definitions using explicitly
pinned approved metadata-model releases. It exposes workflow nodes, instructions,
responsibilities, predecessor relationships, input/output types and additional required
properties. The graph picker prevents cycles, deleting a node removes its incident links,
and source-required fields remain required. Every explicit stored binding stays visible,
including unresolved additions associated with pending proposals. Workflow responsibilities
do not grant permissions. Workspace selection currently accepts an existing public space
code or project identifier; guided workspace browsing/creation remains T086.

Catalog refresh never replaces a release pin. Unpinning requires first removing its node
bindings. Type choices reject ambiguous namespace/code references, and property resolution
reports incomplete/conflicting definitions. Cached artifacts have a 64-release/128 MiB
serialized-content budget. A change to native activation status can refresh while source
content under the immutable identity remains protected. No package-preparation step, source
submission or native activation is part of process composition.

Draft saves and publication retain exact idempotency keys, payloads and revision conditions.
Uncertain replies lock the captured request for explicit retry; known receipts are polled
with bounded time/count limits. Success requires a matching completed process result.
Validation, conflict and failed-operation responses retain entered text and metadata bindings;
pruned/inconsistent results require operation inspection. New saves update the browser URL
without discarding the editor. Editing again removes the earlier success notice. Publication
requires the saved draft and no pending proposals. Explicit historical revisions are read-only,
and the previously published revision remains immutable after later draft edits.

The initial browser test failed on missing Data models navigation. Final validation passed
16 actual WASM/Chromium cases, including four editor cases, source constraint preservation,
two-node composition, empty bindings, historical inspection, exact uncertain retries,
pending/failed receipts, conflict retention, pending-reference visibility, stable pins,
keyboard operation and 200% zoom. Full `make check` passed 163 Rust tests and 742 Python tests;
WASM Clippy and asset relocation checks passed. Evidence:
`artifacts/acceptance/t075/summary.json`. These controlled API browser tests do not certify
native metadata round trips or performance. Full US2/G01–G14 acceptance remains T079.

## T076 completed inactive metadata proposals and source review UI

The shared browser editor can extend complete supplied metadata bundles with flat types,
properties and assignments, vocabulary definitions/terms and typed object relationships.
New fields expand through existing C3 descendants; editing a declared requirement propagates
to its inherited expansions. Labels and descriptions can be changed without replacing the
rest of a definition. All untouched BAM definitions, source locations, behaviors, constraints
and provenance remain intact. Search and paging expose the full candidate. Unapplied field
edits must be applied or discarded explicitly; partial addition forms survive pending or
failed saves. The UI never prepares or executes upstream Python.

Proposal resource revisions and candidate revisions are displayed separately. Exact saved
review packages download locally after checking the returned proposal identity. Source
submissions remain external actions; the UI only accepts HTTPS evidence references for the
server's trusted verifier. It displays each authority, reviewer, decision, policy, source,
verification state, candidate digest and reviewed baselines. No local approval control exists,
and candidate definitions remain inactive even after verified source approval. Audit revision
selection is read only; the UI links earlier revisions seen in the mounted session without
claiming a complete revision listing.

The additive `proposed-declarative-source` inventory method distinguishes edited candidate
inventory from independent source evidence. Supplied catalog ingestion rejects it. A reviewed
immutable candidate can retain that method, while source review, trusted inventory evidence,
technical validation and native compatibility remain separate gates. The shared process and
proposal receipt controller preserves exact intent/key/revision after uncertain replies and
checks typed terminal results before reporting success. Response budgets now accommodate
full BAM proposals, review packages and negotiated large proposal receipts.

`make check` passed with **168 Rust tests and 742 Python tests**. All **21 actual WASM/Chromium
browser tests** passed, including five proposal cases, full pinned BAM preservation and large
package download, source-review states, revision history, paging, escaped inputs and durable
retry/failure behavior. Three cross-boundary editor tests passed, including the full BAM C3
extension and rejection of missing inventory trust or supplied-catalog promotion. WASM Clippy,
asset relocation and final contract validation passed. Receipt:
`artifacts/acceptance/t076/summary.json`; final package:
`artifacts/ui/proposal editor final ü`. These controlled observations do not certify native
governance or full product compatibility. T077 supplies activation/status/history screens;
T079 remains the real US2/G01–G14 acceptance gate.

## T077 completed model status, activation previews and application history

The shared UI now separates installed-model status from catalog availability, shows each
published version/source/native revision and provides guarded activated-source exports.
Application history is paged, can be scoped to a model, and retains exact source, operation,
preview, actor/time and source-review observations. Historical evidence is labeled as such.

Preview creation selects a catalog release or an approved proposal's exact candidate, using
a fresh native revision from capabilities. Pending/unapproved proposals and unavailable
catalog entries cannot be selected. Preview pages display all changes, exact per-definition
record counts, governance/compatibility blockers and expiry through bounded search and
paging. Readable definition labels retain access to exact JSON Pointer references. Expired,
stale, blocked, read-only and unresolved previews cannot enable activation. The request binds
the preview ETag, native revision, bundle revision and original idempotency key. A matching
completed application receipt is required before reporting activation; pending, failed,
pruned and mismatched results remain distinct. All authority/native checks remain server-owned.

`make check` passed with **170 Rust tests and 742 Python tests**. All **27 actual WASM/Chromium
browser tests** passed, including six activation cases and all catalog/process/proposal/auth/
management regressions. Checks cover exact impacts above JavaScript's integer precision,
history paging, conditional requests, large artifact/history response budgets, uncertain
retries, rejected/stale/expired/blocked states, mismatched completed receipts, source candidate
selection, export and capability gates. WASM Clippy, asset relocation and whitespace checks
passed. Frozen receipt: `artifacts/acceptance/t077/summary.json`; final package:
`artifacts/ui/model activation reviewed ü`. These controlled UI/API observations do not
qualify native compatibility. T078 packages supplied metadata; T079 remains real US2/G01–G14
acceptance and current native governance qualification.


## T078 completed catalog distribution and startup integration

The reviewed product build plan pins every distributed artifact, with a production
BAM v0.20.0/v0 manifest and a separately marked synthetic quality-provider example.
`xtask catalog build` validates pinned hashes, contracts and provenance before creating
fresh output. Relative resources relocate together; existing output and symlinked or
escaping inputs are rejected. Original BAM notices, licensing, contributor attribution
and exact preparation metadata accompany the bundle. Re-running the pinned preparation
from the tracked inputs reproduced the exact existing bundle hash.

`resources.catalog_root` is explicit typed configuration with the existing file-relative,
environment and command-line precedence. Catalog resources cannot overlap native content
or mutable application storage. Normal server startup verifies anchored, bounded resources
before service admission, installs the immutable catalog atomically/idempotently in the
control database and exposes authenticated catalog reads. No native model is activated.
Production loading rejects fixture manifests, and production reads hide fixture releases.

`make check` passed with **176 Rust tests and 742 Python tests**. A real PostgreSQL and
ordinary server-startup HTTP test, using a fresh isolated database copy, verified all
**11,996 BAM definitions**, authenticated availability, read-only capabilities, unchanged
native metadata, absent installed models, idempotent reinstallation and rejection of a
corrupt distribution before database registration. Three offline CLI checks ran from an
unrelated working directory and verified production/fixture separation. The packaged
resources are `artifacts/catalog distribution ü`; frozen receipt:
`artifacts/acceptance/t078/summary.json`. This establishes distribution and inspection,
not native activation or full US2 acceptance. T079 remains the governance/native-round-trip
gate. BAM's absent institutional terms were not invented or silently substituted.

## T079 completed: measured governance acceptance

The public governance scenarios now execute real HTTP services, the packaged WASM UI
and a dedicated physical copy of the patched native 7.0.0 installation. Source-review
observations live in a separate fixture database; runtime credentials cannot author
source decisions. Existing native acceptance fixtures remain separate. Only the
physically fenced generation container receives native mutation credentials.

All **six registered API/native cases and two registered browser cases passed** from
unrelated working directories. The standalone supplied-catalog scenario also passed,
verifying all **11,996 BAM definitions** before activation. These cases cover G01–G14
within the implemented interfaces, explicit process bindings, immutable published
revisions, source-review export and authority inheritance, approval bypass rejection,
review refresh and candidate invalidation, and a second provider using the same services.
The browser checks retain edits after validation, lost responses and concurrent changes,
and distinguish queued activation from its completed receipt.

Approved native metadata updates completed through the durable queue, followed by
physical handback and independent openBIS API readback of types, properties, assignments,
vocabularies and terms. Stale previews, revoked permissions/reviews, changed candidates,
in-use term removal, incompatible datatypes and missing required values were rejected.
Interruption before a decision required actual container/storage/SQL fencing and restricted
recovery before aborting. Durable commits completed despite source unavailability.
Publication barriers prevented partial catalog/native-model visibility; recovery left no
unresolved participants or duplicate publications. The storage probe's held descriptor
could not write after retirement.

Research-row digests, native history, committed files, all three database schemas and
durable DSS configuration remained unchanged. Native login/event and DSS registration
row digests are retained separately because Java restart renews sessions and service row
IDs. Storage-fencing probe files are also inventoried separately. No native schema changes
or replacement institutional vocabulary terms were introduced.

`make check` passed with **176 Rust tests and 742 Python tests**, in addition to the
eight registered integration cases. Receipt: `artifacts/acceptance/us2.json`; detailed
reports and failed-attempt evidence remain under `artifacts/acceptance/t079`. The receipt
verifies exact executable, source, UI and input hashes for all nine final scenarios.
Commands and fixture bindings are documented in `docs/governance-development.md`.

The original G07 acceptance assertion was corrected: a base-only edit changes
`candidate_revision` and invalidates approval, but preserves `candidate_digest` when
canonical bundle content is unchanged. The final tests independently check changed bases.

This is controlled fixture evidence, not actual BAM maintainer approval, production
write admission or full compatibility certification. BAM's absent institutional
vocabularies still block native activation of the complete baseline. Guided record-entry,
Linux desktop and SDK parity remain assigned to later tasks. BAM executable behavior
qualification retains its separate T060 evidence. T080 begins the guided-submission
contract before form implementation.

## T080 completed: explicit guided-submission contract

Create/update record requests and dataset-registration transfer targets now accept an
optional, non-null `ProcessSubmissionContext` identifying an exact published process
revision, node, input/output role and pinned metadata type. The contract defines native
and process-required value validation, workspace/access checks, generated and omitted
values, idempotency, staged-registration revalidation and atomic control-only provenance.
It preserves ordinary native writes and the existing 96-operation API. Context-only
updates, caller approval flags, missing revisions and context on file-only transfers
are rejected. Already approved, usable metadata does not require fresh upstream review.

The shared Rust DTOs and independent schema/typed corpus include the new representation.
A red worker test demonstrated that merely adding an optional field would otherwise let
an older worker silently discard it. HTTP admission and native decoding now explicitly
reject context until T089 assembles enforcement; the feature remains unadvertised.
No guided mutation, control migration or native schema change is claimed by this task.
T089's migration path is now the next available `0027_process_context.sql`, and transfer
implementation/tests carry the same context and publication requirements.

`make check` passed with **178 Rust tests and 755 Python tests**. The independent schema
oracle passed 585 cases. Receipt: `artifacts/acceptance/t080/summary.json`. The US2 receipt
retains its own earlier code/executable hashes rather than being relabeled as a later run.
T081/T082 define guided-form tests before the view models, fields and screens are built.


## T081–T082 completed: form tests before implementation

Six typed form cases cover canonical ordering/labels/help/units, generated and
managed fields, source and process requirements, incomplete metadata, precision,
null/absence/empty values, and references/multiplicity. They are registered in the
UI crate and unit check target. The expected initial compilation failure (missing
`forms` module) is retained in `artifacts/t081-form-view-models-red.log`.

Three registered `record-forms` integration scenarios cover create/edit/link,
recoverable errors and duplicate submission, and keyboard/focus/zoom/loading/empty
states against a published seeded process. They require fresh browser/native
observations and explicit fixture settings; missing execution never passes or
skips. All three initially fail because `test-ui --client browser --suite forms`
has no executor yet (`artifacts/t082-record-forms-red.log`). These are test-writing
completions, not passing UI acceptance; the executor and evidence remain T090.


## T083 completed: typed form presentation

`crates/ui/src/forms/` now derives ordered native field labels, sections, help,
units, generated/managed/hidden behavior, structural placement options and exact
published process/node bindings. Native and source-required constraints accumulate
with node requirements. Missing or ambiguous definitions and incompatible pinned
property kinds/multiplicity/targets reject derivation. This is presentation, not
server permission or mutation admission.

The text-backed value codec reparses edits without floating-point conversion and
keeps null, omission, empty text, empty arrays and array null members distinct.
Eight targeted tests passed (`artifacts/t083-form-view-models.log`), including
edited-value rejection and pinned-definition drift. Native UI Clippy passed;
WASM widgets and end-to-end guided acceptance remain T084–T090.


## T084 completed: lossless field controls and authorized choices

Shared WASM controls now render labels/help, explicit unchanged/unset/value states,
Boolean choices, precision-preserving numeric text, multiline JSON/XML, timestamps,
and ordered arrays with distinct null members. Generated/managed values are read
only and hidden assignments produce no control. Choice lists use paged public
vocabulary/reference endpoints, session invalidation, loading,
error and empty states. Native server validation remains authoritative.

The 20-test UI foundation suite passed, including relocated endpoint and paged
choice/filter observations (`artifacts/t084-field-transport.log`). WASM-target
Clippy passed (`artifacts/t084-wasm-clippy.log`). These component checks do not claim
browser/native workflow acceptance; route assembly and T090 are still outstanding.


## T085 completed: retained drafts and durable save state

The editing draft retains all inputs and the original revision, emits only changed
native fields, preserves unset versus omitted values, and gates guided context on
advertised server support. Existing durable receipt handling now exposes structured
problems to record forms, retains the exact intent/key after uncertain responses,
polls accepted operations, and only accepts a matching completed entity result.
Field errors link to known controls and focus the error summary; conflicts never
silently update the precondition or overwrite edits.

The 12 form-model/save and 22 UI foundation tests passed, including duplicate-request
payload/key/revision preservation and rejection of premature successful results.
WASM Clippy and full `make check` passed (`artifacts/t085-unit-final.log`,
`artifacts/t085-wasm-clippy.log`, `artifacts/t085-make-check-final.log`).

Reference choices were corrected for the current core listing capability: server-side
filters are not implemented until the later search tasks. The widget now filters each
authorized page locally, preserves its continuation cursor, and supports exact-id
lookup. It never silently issues an unsupported filtered query or pretends to have
searched all pages. This behavior has a transport regression test.


## T086 completed: workspace and placement selection

The shared UI now has a paged `/workspace` view for authorized native record lists,
space/project creation through durable public mutations, and a reusable placement
selector for shared, space, project, collection and object destinations. Creation
requires advertised write support and remains subject to server authorization.
Empty and loading states explain the next action; opening workspace management in
another tab preserves a research form's input. Selected native placement identities
are retained across paging.

WASM-target Clippy passed (`artifacts/t086-wasm-clippy.log`). Record links are assembled
with their create/edit/detail destinations in T087; browser/native workflow validation
remains the explicit T090 checkpoint.


## T087 completed: research create/edit/detail routes

The shared application and HTTP shell now serve `/records/{kind}/create`,
`/records/{kind}/id/{id}`, and its `/edit` route. Identifiers remain encoded opaque
values. Creation loads a native type and all assignment definitions, then verifies
that the type did not change during loading. Editing uses the same controls and
retains the original record revision. Space/project edits use their native description
and placement operations. Detail pages expose identifiers, location, attribution,
exact values and authorized navigation without interpreting stored markup.

Five real packaged-browser tests against a controlled public API pass: exact create/
edit values, local/server error focus and retained inputs, lost-response replay and
pending state, arrays/authorized choices/keyboard/200% zoom, workspace creation/empty
types, and read-only browsing (some checks share a test). The initial browser run
caught a completed-save message hidden by the dirty-state flag; the fixed run is
`artifacts/t087-browser-final.log`. Relocated HTTP shell tests, WASM Clippy, and full
`make check` passed: 194 Rust tests and 755 Python tests, with 33 integration tests
not included in that unit run. See `artifacts/acceptance/t087/summary.json` for frozen
asset/source/check hashes. This evidence uses controlled API replies, not native
writes or process-context enforcement; those remain T089–T090.


## T088 completed: explicit research relationships

Record detail pages now page authorized relationships and offer separate metadata
reference and parent/child controls. The metadata path requires an editable reference
assignment and the declared target type; parent/child requests never include a property
code. Targets must be read successfully through the public API before submission.
An inaccessible target produces a generic unavailable message and no write. Native
authorization, membership, cardinality and graph rules remain server responsibilities.
Target links retain encoded source context and offer a return link without accepting
arbitrary redirect destinations. Submitted mutations use the existing durable receipt.

Six packaged-browser cases pass, including both relationship meanings, return navigation,
keyboard submission and inaccessible-target handling. The prior five form cases also
pass with restored destination selection and no empty error banners. The first relationship
test failures were assertion/timing issues: its exact text locator included a neighboring
inspection link, and keyboard focus ran before target verification enabled submission.
The corrected final run is `artifacts/t088-browser-final.log`. Unit, WASM Clippy and full
repository checks passed; `artifacts/acceptance/t088/summary.json` records their hashes.
These remain controlled public-API observations. T089 now assembles guided submission
validation and control-only provenance before T090 runs native acceptance.


## T089 completed: enforced process submissions and retained provenance

Creation and editing can select an explicit published process/node/input-or-output
binding. The form pins that revision and loads its approved catalog releases; native,
source, and node requirements accumulate. Inconsistent bindings cannot create guided
forms. The initial withdrawal restriction was superseded by the user's 2026-12-29
clarification: a published process retains its approved release for new submissions.
Empty vocabulary/reference selections now fail locally.
The selector shares the page session generation, avoiding cancellation of its parent load.

Native worker enforcement resolves the exact immutable approved composition, authorizes
both selected and current process workspaces, locks and checks native definitions, and
validates the complete resulting record (including unchanged and generated properties).
Required-field feedback includes only editable authorized fields. Migration 0027 adds
control-only immutable intent, validation-feedback and submission records. The commit
decision rechecks the observed head; publication atomically retains context and receipt.
Recovery follows the existing durable decision without substituting newer process edits.
The feature is advertised only by explicitly assembled enforcing services; default runtime
assembly and production qualification remain later tasks.

Seven packaged-browser cases pass, including pinned context after a later draft edit.
Five scenarios in the real PostgreSQL coordinator test cover replay, missing intent,
changed result identity, changed head before decision, and recovery after a durable commit.
The participant is a separate controlled test database, not native openBIS. Full checks
pass (203 Rust, 755 Python; 35 integration tests excluded), as does WASM Clippy.
`artifacts/acceptance/t089/summary.json` retains check and asset hashes. T090 now
assembles the physically fenced native form acceptance run; no native compatibility
claim follows from the controlled browser or coordinator tests above.


## T090 completed: native guided-form acceptance

The executor assembles the shared browser UI with the real record worker,
process guidance, control journal and physical single-writer fixture. An original
CC0 forms catalog includes a generated identifier, exact integer score, optional
source vocabulary made mandatory by a published node, multiline notes and a typed
reference. Its semantic inventory and native projection have a preflight test.
Each case verifies that a guided save without the node-required stage fails with
authorized field feedback, rolls back the native insert, and publishes no provenance.

The registered three-case suite passes together (3/3 in 404.54 seconds) against
one frozen executable, UI package, scenario implementation and fixture input set.
`artifacts/acceptance/us3.json` binds each full case report by SHA-256. Creation,
editing, semantic-reference and parent/child linking, contextual navigation,
server-side process requirements and exact values pass. Recovery observes real
queued/recovering/committing states, reuses the same accepted request after response
loss, and retains inputs on conflicts and denied writes. Success appears only after
publication. The keyboard case passes labels/help/focus, actionable filtered-page
states, held-response loading, Unicode and 200% zoom without clipped controls or
horizontal page scrolling. Seven controlled browser tests separately cover literal
empty API pages and other shared form behavior.

The native browser run exposed a multiline source/native presentation mismatch;
the corrected mapping has a regression test. The browser package now exposes
explicit filters on the current record/type page and makes native generated
identifiers read only. Development failures for preservation-query limits,
identifier/code link locators and asynchronous vocabulary options are retained;
the corrected harness passes without manufacturing API responses.

Each case physically hands ownership back to openBIS before independent Java V3
readback. Complete preexisting native rows and history remain unchanged, all three
native database schemas match, and committed file bytes are preserved. The last
handover leaves native generation 92 active. These are isolated fixture observations
with the original synthetic forms metadata; they do not certify full compatibility,
production assembly, real BAM activation or human usability.

The assembler compares stable native library/image identities across deliberate
worker restarts and retains each case's runtime observations unchanged. Its own
source digest is separate from the measured runner inventory. Eight regression
checks cover valid restarts, changed libraries/images/bindings before or after
handover, and changes to the measured runner. The three-case integration suite is
also registered in `make test-integration`. Evidence: `artifacts/t090-record-forms-final.log`,
the case reports linked from `us3.json`, and the separately retained controlled,
WASM, full-check and assembler-test results. Phase 5 is complete; phase 6 begins
with search contract tests (T091).

The final phase-5 checkpoint (`artifacts/t090-checkpoint-check.log`) passes all
required formatting, architecture, contract, lint, type and unit commands: 205 Rust
and 763 Python checks, with 35 integration cases excluded. The native form suite
and seven controlled browser cases remain separately measured.

## T091 completed test definitions: search

`tests/contracts/search.rs` registers three passing wire tests for operand/field
shape, expression-wide depth/node budgets, query bounds and exact numeric strings.
Three further measured scenarios define typed predicate/absence/null/native-array
semantics, query/principal/installation/generation-bound cursor paging, and canonical
access/predicate rechecks across permission changes and index rebuilds. They must
exercise the actual domain evaluator and native service; no generated expected
report is accepted as an implementation. Explicit canonical null is tested at the
domain boundary when a native installation cannot store that case.

The shared US4 harness requires a fresh report, exact run/case identity, patched
reference, source/build hashes and unchanged native schemas. Its executor is not
yet implemented. The expected failing behavioral run is retained in
`artifacts/t091-unimplemented-behavior.log`; `artifacts/t091-wire-tests.log` records
3 passing wire cases and `artifacts/t091-clippy.log` records a clean targeted lint.
This completes test definition only, not search functionality or US4 acceptance.
Wire checks are included in `make check`, and all search cases in the integration
target. T092 now defines transfer behavior before implementation.

## T092 completed test definitions: transfers

`tests/contracts/transfers.rs` adds two passing wire checks for exact size strings,
finalize checksums and dataset-only process context. Five registered measured
scenarios require global multi/empty-file chunk assignment, stable manifest identity,
replay/conflict/checksum behavior, resume and incomplete-finalize rejection, exact
range bytes, ownership, expiry/cancellation and durable publication. Guided cases
require an immutable staged context, final-registration revalidation, no staging
provenance and exactly-once atomic provenance after successful decided recovery.

The tests compile and targeted Clippy passes. The unimplemented executor fails as
expected, with no native fixture started or passing behavior claimed. Logs:
`artifacts/t092-wire-tests.log`, `artifacts/t092-clippy.log`, and
`artifacts/t092-unimplemented-behavior.log`. The unit/integration targets include
the appropriate subsets. T093 now defines native file and publication-crash cases.

## T093 completed test definitions: native files and storage recovery

Four differential cases in `tests/compatibility/files.rs` require DSS/AFS and
availability distinctions, mutable lifecycle/history/attribution, bidirectional
native handover, stable snapshot versions/bytes, and unchanged denied state.
Four recovery groups in `tests/recovery/files.rs` require real process faults
before/after decision, all database/storage participant resolution, no business
resubmission, coherent or unavailable C12 readers, pinned downloads, and refusal
to transfer ownership when fencing/storage fails. They extend C05/C12 coverage;
the older core-record receipts do not substitute for these cases.

Both targets compile and targeted Clippy passes. An attempted C12 run fails at the
still-unimplemented executor, retaining failure evidence without starting native
work. Logs: `artifacts/t093-compile.log`, `artifacts/t093-clippy.log`, and
`artifacts/t093-unimplemented-behavior.log`. The targets are registered for serial
integration execution. No new native file behavior or compatibility pass is claimed.
T094 next defines the shared graphical search/file scenarios.

## T094 completed test definitions: shared graphical search/files

Six cases in `tests/ui/search_files.rs` define typed search and similar-name
navigation, retained filter/return state, honest index readiness and empty states,
DSS/AFS/history/trash/snapshot panels, bounded multifile/empty-file selection,
progress and delayed success, interruption/resume/cancellation/revocation, and
keyboard/focus/labels/200% zoom. `OPENMIS_GRAPHICAL_CLIENT` selects browser or
desktop while preserving the same assertions; the default is browser. The runner
must use the packaged shared WASM, real API responses and actual native readback.

The target compiles and Clippy passes. Its attempted behavioral run fails at the
unimplemented `search-files` UI suite, with no passing UI/native evidence claimed.
Logs: `artifacts/t094-compile.log`, `artifacts/t094-clippy.log`, and
`artifacts/t094-unimplemented-behavior.log`. The integration target includes it.
The combined T091–T094 targeted lint passes, and all five new wire checks pass
(`artifacts/t091-t094-clippy.log`, `artifacts/t091-t094-wire.log`). The remaining
22 behavioral tests/groups are defined but not passing. T095 begins actual typed
search predicates and cursor implementation; US4 acceptance remains T109.

## T095 completed: typed search rules and cursor boundaries

The pure domain evaluator implements bounded boolean expressions, typed operators,
exact decimal/integer comparisons, normalized instants, native array/set equality,
and distinct absent/null/empty values. Sorting is stable by ID and record kind;
unsupported array, JSON and reader-dependent reference sort fields are rejected.
The server boundary normalizes wire values and binds opaque control-store cursors
to the principal, installation, normalized query and index generation. Checkpoints
retain only the last identity/source revision; changed anchors or generations fail
as stale instead of resuming against an invented boundary.

Ten domain tests and eight server search/cursor tests pass. Decimal order is also
checked against an independent bounded integer oracle. Read-only native PostgreSQL
observations confirm non-finite ordering and JSON numeric equality. Full `make check`
passes 228 Rust and 763 Python tests (`artifacts/t095-check.log`); the final reference
sort restriction passes the rerun domain tests and targeted all-target Clippy
(`artifacts/t095-domain-tests.log`, `artifacts/t095-clippy.log`). These are component
results; projection, HTTP search and measured US4 behavior remain T096 onward.

## T096 completed: derived search storage and canonical rechecks

Migration 0028 adds only control-store objects: private typed projections, fenced
worker/checkpoint state, a publication clock and a completed-operation event queue.
Exact byte comparison keys preserve the domain rules, including large exponents,
non-finite values, JSON numeric equality and set membership. Prefix indexes never
substitute truncated values for full comparisons. Updates acknowledge exact events
atomically, so late commits with lower IDs are not lost. Epoch or legacy-generation
changes invalidate readiness; replacement scans and retired-row cleanup are bounded.

The worker reads the native catalog through a publication-protected read-only
adapter. The reader checks canonical access and predicates for every candidate,
including conservative reference predicates under NOT, and rechecks authorization
and publication before returning a page. Capacity exhaustion does not become an
apparently complete empty result. HTTP/runtime integration remains T097.

The real control PostgreSQL integration test passes exact asc/desc keyset paging,
missing/null and numeric/JSON/set cases, source anchors, failed-transaction rollback,
duplicate event suppression, late-event retention, worker token/step/expiry fencing,
and both epoch and legacy invalidation. It seeds synthetic events in a fresh control
database; it does not operate a native writer. Evidence:
`artifacts/t096-control-integration.json`, `artifacts/t096-control-integration.log`.

A separate test against a fresh copy of the actual native 7.0.0 catalog passes full
scan, canonical paging equality for administrator/observer, injected false-candidate
rejection, deactivated-user denial and delta refresh from a controlled completed
event (`artifacts/t096-native-projection.log`). The shared native fixture remains
under Java generation 92. These component tests do not certify physical handover,
coordinated native search acceptance, production assembly or performance.

Full `make check` passes 229 Rust and 763 Python tests, with 35 Python integration
cases excluded (`artifacts/t096-check.log`). The two external PostgreSQL tests are
registered in `make test-integration`. Setup and scope are documented in
`docs/search-development.md`; T097 now connects these services to the public API.

## T097 completed: public search and runtime assembly

The public search endpoint and typed entity listings share one normalized query,
opaque query-bound cursors, canonical permission/predicate rechecks and explicit
ready/rebuilding/unavailable states. Ready pages expose their index generation;
incomplete projections never claim a complete empty search. Direct entity reads
remain available during rebuilds. Runtime assembly runs a bounded projection worker
and attaches the search service with explicit per-instance configuration.

The native-copy HTTP integration test passes authentication, typed filters/sorts,
paging, changed query/caller rejection, invalid operators, generation invalidation,
rebuild state and direct reads during rebuild. An idle worker claim now preserves
projection content stamps; the test checks that polling cannot invalidate ready
pages. Evidence: `artifacts/t097-http.log`. The real PostgreSQL coordination test
also passes again after this change (`artifacts/t096-control-integration.log`).
Full `make check` passes 230 Rust and 763 Python tests, with 35 Python integration
cases excluded (`artifacts/t097-check.log`). These are component results against
fresh database copies, not full physical handover or performance acceptance.
Native Java generation 92 remains active. US4 acceptance is still T109.

## T098 completed: file and snapshot domain rules

The domain now separates file lifecycle, content availability and mutable versus
registered dataset storage. It validates exact revisions and destinations, rejects
recursive directory moves/overwrites, and retains opaque version references in
immutable, bounded snapshot manifests. Missing native attribution remains absent;
logical paths are validated without host-path lookup or Unicode normalization.

The 7.0.0 AFS adapter maps verified reserved paths, snapshot locations and native
history effects. It distinguishes file copy from subtree copy, preserves snapshots
across replacement/move/trash/restore, and reflects their removal on native purge.
Sixteen stages were exercised through Java generation 92 in a new synthetic owner,
with exact byte readback and independent checks. The transactional filesystem library
and installed patched reference were verified. Evidence is pinned in
`fixtures/manifests/openbis-7.0.0-afs-lifecycle.json`; the original run is
`artifacts/t098-afs-lifecycle-verified/observations.json`.

Full `make check` passes 240 Rust and 776 Python tests, with 35 Python integration
cases excluded (`artifacts/t098-check.log`). The new component suites contain six
domain, four adapter and thirteen Python evidence/parser checks. These establish
rules and reference facts, not Rust AFS publication or recovery. Metadata changes
remain explicitly unsupported until their native or control-store mapping is resolved;
named owner-level snapshot composition and storage mutation execution remain T099
onward. See `docs/files-development.md` for setup, constraints and evidence scope.

## T099 in progress: native AFS publication

The user confirmed on 2026-12-29 that per-file descriptions and named snapshot labels
belong only to the OpenMIS control database (FR-032). Migration 0029 implements
annotation revision history, immutable snapshot manifests and sealed publication
intents. They become visible with the completed operation, including after recovery.
Omitted annotation fields remain unchanged; stale revisions, duplicate snapshot IDs,
invalid JSONB strings and missing intents are rejected. Attribution is OpenMIS-only.
The future transfer migration is 0031; applied migrations remain unchanged.

The native reference manifest pins lifecycle, catalog, attribution, collection
placement and mixed file/directory trash observations. The latter preserve the older
entry under its observed timestamp suffix, including when that entry is a directory.
Seven planner tests and 29 Python observation checks pass. The planner retains
snapshot/cache behavior, trash merges, explicit replacement and bounded inventories.
Evidence: `artifacts/t099-kind-collision-plans.log` and
`artifacts/t099-native-file-unit.log`.

The storage participant uses bounded verified copy staging and durable ordered
before/after inventories. Initial owner hierarchies publish in the same decision as
their files; abort leaves committed paths unchanged. Directory timestamp observations
are checked before admission, and final observation size is budgeted before commit.
Read-only source inventories now participate in cross-storage copies, retaining
claims and version checks through abort, commit and restart. All 24 external
PostgreSQL/filesystem tests pass (`artifacts/t099-storage-receipts-integration.json`).
These protocol tests do not by themselves establish native AFS compatibility.

The native owner writer locks and rechecks current rights, owner lifecycle, placement
and FILES registration. Batch preparation uses distinct native sequence allocations
and checks every before-image before modifying a shared collection. Three restored
native database tests pass for first registration, attribution, existing access,
collection attachment, shared state and foreign-transaction rejection.

The application catalog component in `crates/server/src/services/files/catalog.rs`
prepares the main, messages and path-info participants together. It rejects changed
locations and auxiliary identities before admission and rechecks current rights before
preparation. Its four-participant integration harness adds ordered filesystem effects
and verifies commit, abort after permission expiry, recovery after partial resolution,
publication barriers and idempotent replay. Six separate control-extension tests cover
publication, history, bounds, forged attribution, receipt budgets and sealed-intent
recovery. Evidence: `artifacts/t099-snapshot-receipts-verified.log` (seven tests;
the publication test covers five initial-publication scenarios plus grouped snapshot
commit and abort). The three native-owner tests also pass in
`artifacts/t099-native-owner-batch.log`.
Java generation 92 remains active on the original installation.

Grouped capture creates retained native versions in one bounded plan with shared
snapshot directories. Private manifest references bind exact file versions, resource
and owner root. Read-only inventory resolution follows in-owner snapshot relocation,
rejects changed manifest tokens, and never substitutes active or recreated content.
Empty files, duplicate selection, group budgets, abort and retained-version resolution
are exercised by the storage suite. The native integration harness additionally
publishes the retained bytes and control manifest atomically without new native owner,
FILES dataset or message changes. Its public file identities remain fixture inputs.

Snapshot receipts now carry the exact stored control operation revision and attribution.
The decision seals the actual UTC timestamp into the immutable result digest; publication
checks the completed receipt against the sealed template. Recovery and repeated decision
requests reuse the same timestamp. Forged actor/time values are rejected, and receipt
expansion beyond the allowed budget records an abort. Six coordinator regression tests
also pass (`artifacts/t099-coordinator-receipts-integration.json`). Entity-file wire types
now distinguish OpenMIS-only description/metadata/annotation attribution from native
file modification facts, with positive and strict-field round-trip cases.

The native owner reader now uses repeatable-read, read-only transactions and bounded
decoding. Empty authorized owners stay unregistered; custom native locations are used
verbatim. The application read service repeats catalog authorization and filesystem
observations inside the publication boundary. Reads are withheld before final publication,
and a registered owner with missing storage is unavailable. These internal observations
are not public DTOs. Four native catalog tests and the composition test pass in
`artifacts/t099-owner-reads-bounded.log`; a separate filesystem capability test passes in
`artifacts/t099-read-capabilities-integration.json`, including foreign/missing-scope
permits, capacity and symlink rejection.

Full required checks after authorized reads, cross-owner integration and group retirement passed
249 Rust and 801 Python tests, with 35 external Python cases excluded
(`artifacts/t099-check-staging.log`). The native and storage integration suites above
ran separately. Existing UI/desktop manifest warnings about unused dependencies remain.

T099 is complete at the native adapter and coordinated participant boundary for the
verified reference profile: three native databases and one AFS storage resource.
Group capture, retirement, metadata extensions, authorized observations and logical
command staging have component and composition tests. Public file identity, complete
file DTOs and concrete endpoint/worker assembly belong to T102/T104; they are not
provided by the fixture mutation harness. Transfers and complete C05/native handover
qualification remain T100–T109. Cross-resource AFS commands fail explicitly as
unsupported; multi-resource compatibility is not certified and must be qualified
before such an installation can pass T109/T150. See `docs/files-development.md` for setup
and the distinction between native facts and control-only annotations.

Additional cross-owner evidence pins same-storage native file/directory copies and
moves in `fixtures/files/openbis-7.0.0-afs-cross-owner.json`. File copies omit history,
file moves relocate it and directory copies/moves retain nested snapshots. The reference
manifest preserves source/report digests and the native missing-root listing error.
Eight planner tests and 36 Python observation checks pass
(`artifacts/t099-cross-owner-plans.log`, `artifacts/t099-cross-owner-observations-tests.log`).
The native composition harness adds five scenarios: aborted first destination copy,
committed file copy, directory copy/move and reverse file move. It verifies all four
participants, exact retained bytes, first-registration messages, unchanged later catalog
rows and replay (`artifacts/t099-cross-owner-publication-composed.log`). Different
filesystem/resource move semantics and public file identities remain unfinished.

Migration 0030 appends immutable snapshot-group deletion records. Ordinary snapshot
reads hide a group only after its deletion receipt publishes. The original manifest
and native retained versions remain; the receipt explicitly reports `purged: false`.
Guards enforce exact group revision, owner, request precondition and sealed intent.
Seven control-extension tests pass, including interrupted-decision recovery, replay,
wrong owner/stale revision/missing intent, forged purge results and preserved audit
history. The native composition test adds commit/abort retirement with four participants
and byte-for-byte identical inventories/catalog rows/messages. Evidence:
`artifacts/t099-snapshot-retirement-verified.log` (eight tests total).
The seven extension tests also verify immutable deletion rows and runtime privileges
in `artifacts/t099-snapshot-retirement-immutable.log`; all six coordinator protocol
regressions pass with migration 0030 in
`artifacts/t099-coordinator-retirement-integration.json`.

The production staging service now derives file-command access roles, authorizes all
owners before private copying, and resolves locations through the trusted catalog.
It preserves existing locations and rejects orphaned native bytes at a proposed initial
location. Initial and cross-owner publication tests use this service and pass
(`artifacts/t099-stager-integration.log`, `artifacts/t099-stager-cross-owner.log`).
It does not replace locked admission, client revision checks or public ID resolution.
Different storage resources are explicitly rejected until their move/copy assembly is
implemented and qualified.


## T100 durable transfer manifests and progress

The domain manifest fixes file order and global 8 MiB chunk numbering without
per-chunk allocation. It preserves Unicode and large integer lengths, handles
empty files, and rejects unsafe/overlapping paths, duplicate keys and budget/overflow
violations. Two server validation tests also bind dataset workflow context to its
requested type and restrict replacement to one file.

Migration 0031 adds immutable transfer identities, principal-scoped idempotency,
private staging keys, durable chunk receipts and whole-file verification records.
Progress changes separately from the manifest revision. Concurrent identical receipts
are idempotent; conflicting hashes, stale manifests, wrong principals, expired sessions
and stale writer generations fail without replacing progress. Application admission
uses an explicit authorization/storage-selection port and does not create native data
or publish a process submission. The exact process context remains in the immutable
request for T102 revalidation.

One finalization operation can bind to a verified transfer. Decision guards reject
missing bindings and altered receipts; the publisher advances transfer state atomically
with the operation receipt. Commit decisions remain publishing until resolution;
abort marks the bound transfer failed. Pre-publication expiry/cancellation keep audit
records, while publishing transfers require operation resolution before cleanup.
These are control-store guarantees, not native byte-publication acceptance.

Five isolated service/control tests pass, including fresh-connection resume, quota and
privilege bounds, concurrent receipt replay, and five publication scenarios (commit,
decided recovery, abort, missing binding and forged checksums):
`artifacts/t100-transfer-final-integration.json`. All six coordinator protocol regressions
and seven file-extension tests also pass with migration 0031:
`artifacts/t100-coordinator-transfers-integration.json` and
`artifacts/t100-extension-regression.log`. Full required checks pass 255 Rust and 801
Python tests, with 35 external Python cases excluded (`artifacts/t100-check-final.log`).

T100 is checked. T101 must still verify actual streamed chunk/file bytes. T102 supplies
concrete native target authorization, result verification, dataset/AFS publication and
guided registration provenance; T103 supplies fenced cleanup and cancellation handling
around decisions. No transfer or mutable-file HTTP capability is advertised yet.
See `docs/transfers-development.md` for component boundaries and fixture requirements.


## T101 verified bounded chunk streaming

The server chunk service binds immutable manifest/index/file/range/length/checksum
claims before streaming. Its two-item queue and 64 KiB buffers are independent of
payload length; a dropped producer cannot masquerade as successful EOF. The storage
participant verifies and synchronizes private artifacts before progress is accepted.
The server repeats authorization, expiry and generation checks after streaming.
Identical retries rehash the request and verify existing staging bytes; corruption
or missing content cannot become a successful replay. Accepted ranges have bounded
owner-authorized pagination.

Complete-file verification requires every chunk and the exact checksum set. It streams
one verified artifact at a time through bounded metadata pages, including empty files,
and seals checksums only after every assembled file passes. No SQL transaction is held
while receiving or copying bytes. Artifacts remain private inputs to T102; unclaimed
images after races, interruption or revoked access await T103 fenced cleanup. There is
no new migration beyond 0031 and no public transfer route yet.

Five service/filesystem tests pass (`artifacts/t101-chunks-final-integration.json`),
covering an independently specified 8 MiB + 17 byte source, exact assembled bytes,
reader-buffer bounds, empty/Unicode files, wrong ranges/length/hash, replay, ownership,
timeout, late expiry, corrupt staging, access revocation and foreign installations.
All 26 storage protocol tests pass (`artifacts/t101-storage-final-integration.json`),
including two new verified-staging/assembly cases. All five transfer-control regressions
also pass (`artifacts/t101-transfer-regression-integration.json`).

The final path review preserves ordinary colon-containing names while rejecting drive
prefixes; its domain regression is included in the full required check. That check passes
255 Rust and 801 Python tests, with 35 external Python cases excluded
(`artifacts/t101-check-final.log`). T101 is checked. These component results do not replace
T109's 10 GiB memory/concurrency and native handover qualification. Native dataset/AFS
finalization and its concrete access/result-verification adapters remain T102.


## T102 finalization components (in progress)

T102 remains unchecked. Migration 0032 atomically retains published transfer resource
identities after operation body pruning; all five transfer protocol tests pass with it
(`artifacts/t102-transfer-publication-integration.json`). Prepared bytes and durable
commit decisions alone expose no resource IDs.

Fresh patched-native DSS observations cover collection, space-object and collection-bound
object owners, multi-file folders, empty/binary/Unicode/colon paths, exact downloads,
main/history/messages rows and pathinfo size/CRC32/timestamp metadata. Evidence and helper
identities are pinned by `fixtures/manifests/openbis-7.0.0-physical-uploads.json`; nine Python
checks pass. These are native reference observations, not OpenMIS compatibility acceptance.

Complete private-tree staging and v3 storage intents preserve index timestamps through a
single root publication; v1/v2 recovery remains supported. All 30 storage protocol tests
pass, including interruption at publication/cleanup, protection of unexpected children,
and creation of missing ancestors only within the commit decision
(`artifacts/t102-tree-placement-integration.json`). Source artifacts remain intact. Abandoned
unadmitted trees still require T103 fenced cleanup.

Physical main-catalog creation and pathinfo registration now have six passing isolated
native adapter tests (`artifacts/t102-physical-batches.log`), including bounded insert
batches and unchanged container behavior. Full required checks at the catalog checkpoint
passed 255 Rust and 810 Python tests, with 35 external Python cases excluded
(`artifacts/t102-primitives-check.log`). The physical finalization worker has since been
composed and tested as detailed below; native admission access and AFS upload/replacement
composition remain in progress. See `docs/transfers-development.md`.


Migration 0033 retains immutable worker verification input for each bound finalization.
Commit now requires matching planned/public resource identities, and changed verification
input conflicts. All five transfer-control tests pass with six publication scenarios,
including a new missing-intent rejection (`artifacts/t102-transfer-intent-integration.json`).
The stored private intent neither publishes a result nor proves native correctness; its
physical adapter verifier now consumes this document, as detailed below.


The physical dataset worker now coordinates main, messages, pathinfo and a complete
staged tree, with native permission/property validation, retained private verification
inputs and read-only recovery. All seven native integration tests pass; the integrated
pipeline covers six ordinary/guided commit, abort and recovery scenarios using chunk
streaming, four files, exact pathinfo and native creation messages
(`artifacts/t102-physical-verification-integration.log`). Recovery additionally rejects
changed physical flags, pathinfo checksums and creation-message contents until the isolated
fixture rows are restored. Missing source-required metadata
rolls back native rows and bytes and retains required-field feedback. Guided provenance
is tied to the immutable transfer context and original dataset revision and publishes
atomically with the completed transfer. Eleven controlled process-journal scenarios also
pass, including six transfer cases (`artifacts/t102-guidance-integration.json`). Full
required checks pass for this worker: 255 Rust and 810 Python tests, with 35 external
Python cases excluded (`artifacts/t102-physical-worker-check-final.log`). T102 remains unchecked pending AFS
upload/replacement finalization, concrete native transfer-access assembly and dispatch;
T103–T105 still own cleanup and public routes.


Transfer status visibility is now separate from staging/write eligibility, with six passing
chunk tests (including write-only revocation during streaming), five transfer protocol
tests and a rerun of the controlled provenance suite. AFS upload staging plans complete
verified files and implicit shared parents under the original ordered-storage protocol;
collisions and reserved paths fail, and derived caches are invalidated. Nine pure plan
tests, all 31 storage tests and the native AFS registration/history regression pass
(`artifacts/t102-afs-upload-plan-final.log`,
`artifacts/t102-afs-upload-storage-integration.json`,
`artifacts/t102-afs-native-upload-final-integration.log`). The full required check passes after these additions: 256 Rust and 810 Python tests,
with 35 external Python cases excluded (`artifacts/t102-upload-components-check.log`). T102 is still unchecked; stable public file identities,
AFS transfer-bound finalization/recovery, concrete admission access and worker dispatch
remain before cleanup/routes can be completed.

Stable mutable-file identity components now use migration 0034, descriptor-anchored
filesystem/inode/birth-time keys, opaque IDs and sealed before/after bindings. New and
replacement bindings publish atomically with the operation; abort and recovery preserve
the original identity until completion. Annotation projections follow coordinated owner
moves without rewriting audit events. Retired IDs cannot be recycled by recreating a path.
All 32 storage tests and four registry integration tests pass, including five publication
outcomes and stale/foreign permit rejection (`artifacts/t102-identity-storage-fixed-integration.json`,
`artifacts/t102-identity-control-final-integration.json`). Coordination all-target Clippy
passes. Full required checks also pass: 256 Rust and 810 Python tests, with 35 external
Python cases excluded (`artifacts/t102-identity-check.log`). T102 remains unchecked: these components
still need the AFS transfer finalizer, concrete native admission and worker dispatch.

## T102 completed: transfer finalization and recovery

AFS uploads and replacements now publish native catalog state, creation messages,
bytes, stable file bindings and typed transfer receipts through one coordinated decision.
Replacement retains its file identity and logical name. New identities remain private
until publication; abort preserves the before-image. Recovery reads sealed catalog and
identity evidence, verifies exact filesystem contents even when a participant already
records resolution, and refuses inconsistent native/storage results.

`NativeTransferAccess` performs read-only owner, permission, lifecycle, parent/replacement,
native definition and published-process checks. It allocates no native identifiers and
creates no submission provenance. Worker validation still retains the necessary native
locks and publishes guided provenance atomically. `TransferDispatcher` checks exact
job leases and existing operations before reading or assembling staging; an expired
staging session cannot prevent recovery of a previously decided operation.

The final native regression passes 20 tests: four AFS catalog tests, one multi-scenario
AFS publication test, eight transfer/admission/dispatch tests and seven physical dataset
tests (`artifacts/t102-transfer-final-native.log`). Storage and identity regressions pass
32 and four tests (`artifacts/t102-identity-storage-recovery-integration.json`,
`artifacts/t102-identity-control-recovery-integration.json`). The required `make check`
passes 256 Rust and 810 Python tests, with 35 external Python cases excluded
(`artifacts/t102-transfer-final-check.log`); an additional fixture restart regression and
its Python formatting/lint checks pass (`artifacts/t102-fixture-startup-check.log`).
Long-lived isolated test clusters now use file-backed dynamic shared memory; retained
prepared transactions were verified unchanged during their restart. This fixture change
does not alter the Java reference. Cleanup is T103, public routes T104–T105, file/client
handover and 10 GiB qualification T109, and full production qualification T150.


## T103 completed: transfer stopping and fenced cleanup

Cancellation now records immutable stop intent and a typed receipt atomically.
Current native visibility is checked for every request and replay. Staging transfers
stop immediately; publishing transfers remain `publishing` until verified ABORT
publication. An existing durable decision returns `TooLate` and cannot be reversed.
Expiry uses the same decision lock with bounded keyset pages, preserving decided
work for recovery. Status exposes current retained progress and completed resource
IDs, including while its own publication is pending; a regression first reproduced
the previous self-blocking status read.

The maintenance service reclaims private staging objects only with verified physical
fencing and blocked admission. Root-bound cursors, descriptor leases, bounded tree
inventories and an installation lock protect deletion. Every immutable storage-stage
claim and every nonterminal accepted chunk is retained. Native content and recovery
journals/backups are untouched. A disconnected caller does not release the blocking
worker's locks; recovery activation waits until deletion exits. Unknown names remain
untouched and symlinks fail closed. Migrations 0035/0036 add stop intent and the private
chunk-token lookup index, without rewriting earlier migrations.

Validation: `artifacts/t103-validation.json` records `make check`, eight control tests,
nine native AFS transfer tests, and the physical fenced-cleanup scenario. The native
suite exercises cancellation/expiry through verified rollback and refusal after a
commit decision. The cleanup suite retires an isolated fixture process and checks
orphan/tree reclamation, retained resumable/decided content, repeatability, symlink
rejection, stale generations, and caller-disconnect lock retention. These are isolated
fixture results; T104/T105 still own HTTP assembly and T150 production qualification.

## T104 completed: authorized file/snapshot endpoints and durable workers

Six read operations are implemented: file listing, file detail, current/captured-version
downloads, snapshot listing, snapshot detail, and snapshot entries. They are advertised
only when their services and authentication are explicitly attached. Native owner
permissions and publication barriers protect every view; opaque cursors bind the actor,
owner, query, page size and observed revision. Native file IDs are discovered under the
owner barrier and annotation attribution remains separate from native metadata.

Listings capture bounded filesystem metadata without hashing every file. Staging and
publication retain full byte verification. Snapshot summary pages select bounded
metadata projections rather than loading all complete manifests. Authorized snapshot
metadata remains visible with missing storage; retired groups are hidden and invalidate
pagination. Migration 0037 adds a captured-version lookup index without modifying prior
migrations.

Downloads pin the selected descriptor, verify its metadata and object identity, and
hash only that file. Captured versions additionally require their recorded checksum.
Range selection and response headers are shared with immutable dataset downloads.
Streams retain bounded concurrency slots, recheck current sessions/native owner access
between chunks, and stop on unexpected in-place modification. A retained version may
survive group retirement and native relocation; unavailable bytes never fall back to
the current file. Private storage references and roots are absent from public DTOs.

The native publication scenario and 11 transfer/read scenarios pass in
`artifacts/t104-downloads.log`, including direct/group permission revocation, stale
cursors, byte ranges, empty files, backpressure, pinned replacement reads, captured
checksum tampering with restored timestamps, retirement and unavailable storage.
Targeted all-target Clippy passes in `artifacts/t104-download-build.log`.
The full `make check` passes 256 Rust and 811 Python tests, with 35 external Python
cases excluded (`artifacts/t104-reads-check.log`).
The existing dataset HTTP range/stream scenario and the descriptor-pinning capability
regression also pass (`artifacts/t104-read-integration.json`). The first regression
invocation used an inaccessible saved native port and omitted unrelated fixture inputs;
its setup failures are retained in the corresponding `*-fixture-before.log` files.
The corrected run uses the explicit original fixture socket with read-only credentials.

Mutation command decoding is implemented and its two tests pass
(`artifacts/t104-file-command-tests.log`). Restore retains the distinction between an
omitted parent and an explicit root destination. A regression reproduced missing
annotation attribution in recovered receipts; the fix seals the same durable timestamp
as the stored annotation and rejects forged attribution/content. All nine extension
tests pass (`artifacts/t104-annotation-receipts.log`), with the original failing case
retained in `artifacts/t104-annotation-receipt-before.log`. These changes follow the
full read checkpoint above. All nine mutation routes and their durable workers are
implemented and the final full project and storage-participant checks pass. Transfer HTTP assembly remains T105; 10 GiB qualification and production
qualification remain T109/T150.

The read-only submission service validates typed logical input and current visibility;
the matched worker performs native write authorization and revision checks under locks.
`FileMutationDispatcher` resumes existing operations before staging, including after
lost responses and after labels/bindings are retired. Mutation receipts retain authorized
native owner scope and recheck a file's current owner before disclosure. HTTP transport
rejects missing/weak preconditions, unknown fields, unexpected bodies and unbounded input.

Migration 0038 retains immutable private recovery input. The verifier checks the native
catalog, messages, path-info, storage journal, object identities, control binding intent
and exact receipt (including decision-sealed extension attribution). New directories and
copies publish complete staged trees; admitted projections supply their stable object
identities. Moves/trash/restoration preserve surviving IDs, copies allocate new IDs,
and purge retires affected identities. Native trash directory merges return the surviving
trash directory and track colliding children through their native renamed paths. Their
not-yet-known final directory timestamp stays null in the sealed receipt; structural
revisions match the completed tree and GET reports its observed timestamp. Snapshot
creation captures active files using the owner's file-list ETag; label retirement keeps
native versions and audit manifests.

All 27 native-copy/composition cases pass in `artifacts/t104-all-native.log`: one composite
publication scenario, seventeen transfer/file/HTTP cases and nine extension cases. These
include all nine write routes with duplicate and post-completion replay, recovery after
commit decisions, recursive mutations, cross-owner movement, native trash merges,
permission expiry before preparation, current receipt revocation, snapshot entry paging,
and version availability after retirement. The shared AFS assembly types now belong to
`services::files`, with compatibility aliases retained for transfer finalizers. No Java
reference data was written by these synthetic native-copy tests.

Final T104 validation is recorded in `artifacts/t104-validation.json`: `make check`
passes 258 Rust and 811 Python tests (35 external Python cases excluded), all 27 native
composition cases pass, and all 32 storage-participant cases pass. The latter exercise
admitted projections, staged directory trees, retained timestamps and actual committed
object identities. Transfer HTTP assembly continues in T105.

## T105 completed: bounded transfer HTTP transport

All six transfer routes are assembled through `TransferHttpServices` and the existing
chunk/publication workers. Creation atomically commits its reservation and typed
operation receipt; an identical retry rechecks visibility without reapplying a consumed
replacement revision. Cancellation retains its original receipt and reports current
status separately. Finalization checks both manifest preconditions, queues checksums,
and resumes durable decisions before private staging. Native permission checks also
cover current published-file and dataset placements. Large manifests and operation
inspection/response sizes have separate explicit bounds.

The exact chunk PUT route bypasses JSON body collection. Authentication and chunk
capacity precede payload reads; fixed framing, declared and actual length, SHA-256,
64 KiB slices, the two-buffer sink, and deadlines bound receipt of bytes. Cookie CSRF
and session revocation are checked during streaming. Opaque chunk cursors bind the
actor, transfer, page size, manifest and progress version; changed progress requires
restarting pagination. No payload or staging path enters an operation receipt.

Validation is recorded in `artifacts/t105-validation.json`: ten control tests, all 25
AFS/physical native cases, and the expanded composite HTTP case pass. The HTTP case
covers an 8 MiB chunk plus a tail, empty files, malformed/interrupted content, identical
and conflicting retries, saturated consumers without reading extra bodies, cookie CSRF,
midstream session revocation, progress paging, preconditions, cancellation, all three
publication target modes, post-decision recovery, and current receipt permissions.
`make check` passes 258 Rust and 811 Python tests (35 external Python cases excluded).
The original failing creation-replay regression is retained in
`artifacts/t105-replay-before.log`. Native testing writes isolated copies only. No new
migration or compatibility/production qualification is claimed; T109/T150 remain open.


## T106 completed search and contextual record navigation

The shared WASM UI now exposes `/records` through the public search capability.
Typed metadata filters reuse the form value parser and authorized choice controls;
exact numbers, arrays, null members and reference identities remain unchanged.
Kind, identifier/code/name, type, location, sort and cursor state survive bounded
URL navigation. Similar accessible matches show their identifiers, types and
locations without hidden-match counts. Relationship and location links preserve
both the immediate previous record and the original selected result across longer
chains; returning to results restores the page, filters and selection.

Readiness is explicit: rebuilding, unavailable or unreported indexes do not produce
an empty-result completeness claim. A stale cursor offers restart with filters
retained, and exact identifier lookup remains independent of the index. Invalid or
oversized state reports an actionable error instead of silently losing context.
The shared value controls now render explicit ARIA invalid-state values; a real
browser regression exposed and verifies that correction. Error summaries focus
after reactive rendering, and the 200% zoom view retains accessible controls.

`artifacts/t106-validation.json` records the final package digests and evidence.
The final `make check` passed 263 Rust and 811 Python tests (39 external cases
excluded). WASM-target Clippy passed. Fifteen real Chromium/WASM browser cases
passed, including four search cases and eleven existing record/authentication
regressions. They use controlled public API responses; native search correctness
remains the separate T095–T097 evidence, full US4 acceptance remains T109, and
researcher usability qualification remains T144. No native research data changed.


## T107 completed dataset, mutable-file, history and snapshot panels

Record details now compose the public dataset inventory, mutable file tree,
available native record history and snapshot-group views. Dataset registration
immutability is explicit. Archived, external, missing, container and unindexed
storage states cannot be presented as empty or successfully downloaded content.
File/directory browsing and snapshot entries retain bounded paging and folder
context. Read-only capabilities suppress mutation controls.

Typed file intents cover directory creation, OpenMIS annotation updates, rename,
move, copy, trash, restore and permanent purge. Destination pickers use authorized
record and directory APIs. Observed revisions and request keys survive uncertain
responses; pending work locks conflicting controls. Outcome validation checks the
completed operation and matching typed effect. Copy cannot accept its original
source identity as a new copy. Permanent purge requires explicit confirmation.
Native attribution and current content versions are shown separately from
OpenMIS-only annotation metadata and annotation attribution.

Snapshot capture uses the owner inventory ETag. Snapshot labels, group attribution
and immutable entry manifests are displayed as OpenMIS additions. Group removal
requires confirmation and a matching `purged: false` deletion receipt; it does not
claim native bytes were removed. Purging a file requires `purged: true` and explains
that retained versions are removed. UI text and exact-version displays preserve the
user's control-database decision without implying native per-file audit entries.

`artifacts/t107-validation.json` records final package digests and evidence.
The final `make check` passed 270 Rust and 811 Python tests (45 external cases
excluded). WASM-target Clippy passed. Twenty-one Chromium/WASM cases passed:
six file-panel cases plus fifteen search, record and authentication regressions.
Checks include read-only mode, lost accepted replies, pending completion, exact
JSON/numbers, deletion confirmation, revision errors retaining inputs, folder and
snapshot paging, unavailable storage, keyboard focus and long Unicode paths at
200% zoom. These controlled responses are UI evidence; native storage evidence
remains T099/T104 and full US4 acceptance is T109. T108 remains responsible for
browser upload/replacement, ranged download and durable transfer controls. No
native research data or native schema changed in T107.


## T108 completed bounded browser transfers and verified downloads

The shared UI now creates and resumes attachments, revision-pinned replacements and
immutable dataset registrations through public transfer endpoints. Dataset metadata
uses the canonical typed forms and optional process/node binding. File/directory
selection preserves relative Unicode paths and empty files. The browser reads bounded
8 MiB slices, computes chunk and complete-file checksums incrementally, and supplies
Content-Length through Fetch. Accepted-chunk pages are verified against selected
content before upload resumes; compact progress ranges have a fixed memory bound.
No whole-file File.arrayBuffer call or whole-file-sized buffer is used.

A session journal retains exact mutation intent and keys across uncertain replies and
reloads, scoped to installation, endpoint and identity. It stores metadata only, has
a 4 MiB limit, and is retired after confirmed terminal outcomes. Recovery also works
without the journal by reopening the public transfer and reselecting its original
files. Local pause finishes only the current bounded request. Staging and publication
are separate actions. Creation receipts are never mistaken for current transfer
state. Publication eligibility handles the server's created/uploading state before
verification; polling follows the durable operation while publication is queued.
Committed results require complete progress, checksums and matching result identities.
Cancellation does not imply success and may be too late; expiry offers a fresh intent.

Dataset, mutable-file and snapshot panels expose downloads with exact version pinning.
Supported writable file handles receive bounded ranges with checked length, range,
ETag and SHA-256. Interrupted downloads resume from the last written range in the same
page. A failed integrity check or cancellation discards the temporary write and
preserves an existing destination file. Browser download-manager fallback explicitly
does not claim verified completion. Byte requests share the existing origin/session,
CSRF, redirect, timeout and concurrency boundary; transfer control responses have an
operation-specific 16 MiB budget.

`artifacts/t108-validation.json` records final package/source digests and evidence.
The final `make check` passed 278 Rust and 811 Python tests (56 external cases excluded).
WASM-target Clippy passed. Thirty-two Chromium/WASM cases passed: eleven transfer
cases and twenty-one file/search/form/authentication regressions. Checks include lost
creation/chunk/finalization responses, resume with and without local state, typed
metadata, revision-pinned replacement, empty files, directory paging, upload pause and
cancellation, too-late cancellation, expiry/restart, read-only controls, ranged download
resume, checksum failure, preservation of existing destination files, fallback download
status, no page errors or external requests, and long paths at 200% zoom. The initial
publication-button failure and corrected run are retained. These are controlled UI
responses; native handover, 10 GiB performance/memory and full US4 acceptance remain
T109. No native research data or native schema changed in T108.

## T109 active: native file acceptance harness

A separate physical-copy openBIS fixture and separate control cluster now run the
verified null-array-history patch. Native database credentials remain confined to
the fenced generation. An explicit storage worker owns the configured committed,
private state and staging roots; its container and exact writable roots participate
in physical retirement. A private Unix socket carries real HTTP responses to API
and browser drivers without publishing a container port. Staging and committed
storage share one mount so publication can use atomic renames.

The harness assembles the actual search projection, dataset/file/snapshot readers,
transfer byte services and native dispatchers. Original `files-source.json` and
`files.bundle.json` supply a synthetic dataset schema and published process context
for acceptance. They do not represent external maintainer approval. Creation now
distinguishes malformed wire requests (400) from valid shapes with invalid manifest
semantics (`invalid_transfer_manifest`, 422), as exposed by the native scenario.

The initial service round trip passed: a 1 MiB file, an empty file and a small file
were uploaded through OpenMIS, published once, downloaded and read back with identical
SHA-256 values through Java AFS after verified retirement. Native schemas remained
unchanged. Evidence: `artifacts/files acceptance t109 ü/evidence/t109-smoke-fourth/case.json`.
The native manifest and chunk contract cases also pass, including immutable context,
same-key conflicts, rejected paths, fixed chunk geometry, duplicate/conflicting byte
retries, actual service restart/resume, failed incomplete/checksum finalization and
single native publication. Logs: `artifacts/t109-manifests-second.log` and
`artifacts/t109-chunks-first.log`; their retained case reports are under the same
configured evidence root. Initial failures remain recorded.

Range and ownership acceptance also passed (`artifacts/t109-ranges-first.log`):
four byte-range forms, unsatisfiable ranges, complete content on stale `If-Range`,
unknown explicit versions and another principal's denied transfer/file access.
The full check before the crash-harness additions passed 280 Rust and 815 Python
tests (`artifacts/t109-check-current-2.log`). The later fixture changes passed
Clippy and 815 Python tests; 56 external cases remain excluded from that unit run.

All four pre-decision native crash cases passed in
`artifacts/t109-before-decision-crashes.log`: before prepare, after the first
database prepare, after all prepares and after the staging journal was synchronized.
The dispatcher exits abruptly without unwinding. Recovery physically retires the
native mutation and storage containers, resolves retained database/storage intent,
replays the terminal result without changing native state, then checks the original
bytes through Java AFS. The interrupted operations abort, with no pending prepared
transactions or storage participants and unchanged native database history.

Recovery must run in the same filesystem UID/GID namespace as the storage broker.
An initial host recovery correctly rejected mismatched file metadata; its operation
was retained, fenced again and recovered successfully. The failed run and its
recovery evidence remain under `t109-crash-before-prepare-first`, with operator log
`artifacts/t109-retained-recovery-second.log`. This did not require weakening storage
integrity checks or recreating the business request.

All seven post-decision crash cases also passed in
`artifacts/t109-after-decision-crashes.log`: after the durable decision, main and
pathinfo commits, movement of the old storage image, publication of the new image,
publication completion and response loss. Recovery completed each retained intent
exactly once after physical fencing, with all database/storage participants settled.
Independent native reads returned the replacement and unchanged unrelated bytes.
Native database history stayed unchanged. Terminal recovery replay preserved the
complete native observation, and HTTP retries after publication/response loss
returned the same completed operation without additional effects. These eleven
crash points are scoped file-publication evidence, not full US4 acceptance.

The OpenMIS-only annotation round trip passed in
`artifacts/t109-control-persistence-second.log`. The same control database survived
OpenMIS → Java → OpenMIS through actual controller activations on the isolated
candidate fixture. A native Java AFS edit changed the current bytes while the
description, snapshot label, immutable entries and attribution remained intact.
The pinned snapshot still returned the original bytes. Retiring its label returned
`purged: false`, hid that group, and retained its audit, native version and a second
independent group. These fixture activations explicitly carry no certification.

This check exposed two retained failures in its first run: the scenario used an
entity revision instead of the required file-list ETag, and the handover audit did
not recognize accepted chunks of terminal transfers. The scenario now uses the
file-list ETag. The production audit validates each retained chunk against its
immutable manifest geometry and SHA-256; unknown, changed or redirected files still
block. A focused audit test passed. The original blocked handover was completed
through the controller (`artifacts/t109-handover55-resume.log`), without deleting
evidence or resetting control rows. Candidate file audits use the configured broker
UID/GID namespace so exact POSIX metadata comparisons remain meaningful.

Native cancellation and expiry acceptance passed all four cases in
`artifacts/t109-cancellation-expiry-first.log`. Before commitment they retain the
original file and terminate the transfer; after commitment they cannot reverse the
replacement. Every case physically retires the old generation, resolves its retained
intent, replays the terminal result, and checks current/unrelated bytes through Java
AFS. Cleanup rejects an unfenced owner and removes accepted terminal-transfer chunks
only after verified fencing. Expiry evaluates the stored expiry instant through the
maintenance service; it does not edit transfer timestamps or fabricate wall-clock
observations. These are native API/recovery checks, with browser checks still separate.

The subsequent full `make check` passed 281 Rust and 815 Python tests, including the
retained-chunk integrity test, formatting, architecture/schema validation, Clippy,
Python static checks and desktop compilation (`artifacts/t109-check-current-3.log`).
The first native browser selection run correctly displayed the queued request; its
driver incorrectly expected publication to have started before dispatch. The driver
now checks the actual queued state. Its retained upload completed through the real
worker and controller handover to Java generation 74
(`artifacts/t109-browser-retained-73.log`); the failed browser evidence is preserved.

Native browser file selection then passed in
`artifacts/t109-browser-selection-second.log`: three real selected files, including
empty and Unicode paths, were read in slices no larger than 8 MiB. Acknowledged
progress was monotonic; success stayed hidden while staged, queued and recovering.
Only the completed durable operation exposed published resources, whose downloaded
bytes matched the selected files. The controller then activated Java generation 76.

Native browser interruption passed in
`artifacts/t109-browser-interruption-second.log`. Losing a real chunk acknowledgement
kept the selected input and original transfer/request key; resume sent only the
missing chunk and published once. Cancellation before decision published nothing;
late cancellation reported the durable decision and eventually showed completion.
Revoked access returned a non-disclosing 404. Evaluating expiry at the stored deadline
made the restart link create a distinct transfer, which was then cancelled. Java
generation 80 was activated through the controller. The first run's incorrect generic
error-text expectation and its decided-operation completion remain recorded in
`artifacts/t109-browser-interruption-first.log` and
`artifacts/t109-browser-retained-77.log`.

The first partial-publication reader run exposed a real stream-continuity defect:
fresh reads correctly returned unavailable, but the file publication barrier also
stopped an already-open original download after 655,360 bytes. The retained operation
was physically fenced, recovered and replayed before Java generation 83 started
(`artifacts/t109-partial-retained-81.log`). The failed run remains in
`artifacts/t109-partial-readers-first.log`.

Pinned streams now use a separate bounded authorization permit. It recognizes only
the immutable transfer intent replacing that exact file under the same owner; it
still checks installation/epoch/publication versions, current native permissions,
current ownership and the pinned descriptor. All other barriers, including access
and definitions even when attached to that replacement, remain blocking. Fresh
downloads and metadata reads keep their ordinary publication guards. Two native-copy
tests passed (`artifacts/t109-pinned-stream-components-second.log`): original-byte
continuity and rejection cases, plus existing range and permission-revocation checks.
The second crash run verified the full original stream and reached successful
fenced recovery/replay. Its post-recovery harness incorrectly assumed physical
fencing also clears the separate graceful-handover admission flag. The corrected
probe verifies blocked mode and sends an actual HTTP write: it returned 503 and
added no job. Public readback then returned the exact replacement and original
snapshot bytes before Java generation 86 was admitted. These retained-case results
are in `artifacts/t109-partial-retained-84-readback-second.log` and
`artifacts/t109-partial-retained-84-admission.log`. The third run then reached native
readback, where Java rejected a single 16 MiB request above its 10 MiB AFS limit.
The harness now hashes native readback in bounded 8 MiB chunks. The complete fourth
run passed in 212.57 seconds (`artifacts/t109-partial-readers-fourth.log`), including
all public-reader checks, the complete original stream, fenced recovery/replay,
replacement and snapshot readback, and independent Java AFS bytes. The earlier failed
runs remain preserved; their operations were settled rather than discarded.

The user's release-withdrawal clarification is recorded in the specification, plan,
data model and governance/API contracts. The guided-transfer contract now requires
successful finalization through an existing published process despite provider
withdrawal of its pinned approved release; permission and native-definition failures
remain rejection cases.

The form view model now follows the same rule: an exact published process accepts
its withdrawn approved release, while blocked native compatibility, mismatched
bindings, draft processes and pending proposals still reject guided submission.
All 20 form view-model tests pass
(`artifacts/t109-withdrawn-form-green-second.log`), and the shared browser WASM
package was rebuilt (`artifacts/t109-withdrawn-ui-build-second.log`).

The first native guided run completed a registration and durable-decision resumption,
then failed in evidence collection because a SQL column alias collided with the
outer observation alias. The corrected driver uses a distinct alias. Its early
exit preceded the planned fenced staging cleanup, so handover correctly blocked
on one unclaimed assembled copy. After checking physical retirement, disabled
writer roles, terminal operations and absence of any chunk/stage claim for that
exact token, the operator retained the file outside staging with its digest and
receipt. No file was deleted. The controller then verified settlement and admitted
Java generation 97 (`artifacts/t109-guided-retained-96-handover.log`). The failed run
and retained file remain under `files-2192974-1798572698777027641`; this is not passing
acceptance evidence. The final recovery step now requests the existing production
fenced cleanup service before native readback.

The second native guided run passed in 141.86 seconds
(`artifacts/t109-guided-second.log`). It verifies immutable staging context,
same-key conflict, provenance published with the completed receipt, continued
submission after authoritative source-review revocation, and rejection after
permission, native-definition or current-workspace changes. Actual fenced recovery
and replay settled the retained dataset registration; production cleanup removed
nine unclaimed/terminal staging objects while retaining three claimed journals.
Independent Java AS/DSS readback returned the exact properties and file bytes for
all three completed registrations. The native fixture returned to Java generation
100. Full `make check` passed 282 Rust and 818 Python tests
(`artifacts/t109-withdrawal-check-second.log`).

The 10 GiB workload driver now performs a truncated chunk body, service restart,
receipt-based resume, streamed hashing/download, cancellation and concurrent public
searches. It records whole-process Linux RSS/HWM observations; those do not certify
the distinct per-stream payload allocation target enforced in T143. Its first
execution acknowledged all 10 GiB after interruption/restart, then retained a
committed decision in recovery because the fixture dispatcher did not renew its
five-minute job lease during verification. The production worker already maintains
leases. Its implementation is now shared with fixture dispatch and recovery rather
than increasing or bypassing the lease. Generation 93 was physically fenced into
blocked recovery epoch 94. Recovery and terminal replay completed with no business
resubmission. A debug-build download exceeded its full-file verification deadline.
Optimized readback then verified exact 1,024-byte ranges at the beginning, 5 GiB and
end of the retained file, with production integrity checks and write admission still
blocked. The controller admitted Java generation 95 afterward
(`artifacts/t109-large-readback-release.log`).
This run is not a passing large-transfer result. Evidence is in
`artifacts/t109-large-first.log` and `artifacts/t109-large-retire-93.log`.

The native search predicate scenario passed in 84.90 seconds
(`artifacts/t109-search-predicates-first.log`), including public HTTP search with an
integer above binary floating-point exactness and invalid-query rejections. The query probe invokes the production Rust
parser/evaluator, including cases the native database cannot represent distinctly.
Fixture session lifetime is now configurable (default 1,800 seconds), so a long
measurement can explicitly request an adequate lifetime without modifying issued
sessions. The updated Python checks pass: 815 tests, 56 integration cases excluded
(`artifacts/t109-python-guidance-search.log`). Full `make check` passed with 281 Rust
and 815 Python tests (`artifacts/t109-guidance-search-lease-check.log`). Four worker
integration tests pass, including work lasting beyond its original lease and refusal
to revive an expired claim (`artifacts/t109-worker-lease-tests.log`); focused Clippy
also passes. The standalone Rust query probe passed 25 predicates and eight invalid
queries (`artifacts/t109-domain-search-probe-second.log`). Three new reporting
regressions verify that handover failures cannot hide the original scenario error
or emit passing evidence. The latest Python suite passes 818 tests with 56 integration
cases excluded (`artifacts/t109-python-failure-evidence.log`).

Native cursor validation passed (`artifacts/t109-search-cursors-first.log`): six
records remained ordered across three pages without duplication; changed query,
filter, kind, sort, limit, principal and installation rejected cursor reuse. A real
Java → OpenMIS handover invalidated the old generation and rebuilt the same result.

Both denied-recovery cases passed in 302.79 seconds
(`artifacts/t109-failed-recovery-first.log`). An intentionally invalid isolation
inventory and an inaccessible storage state directory each prevented ownership of
recovery. Native observations and the durable decision remained unchanged. After
restoring each exact obstruction, verified fencing, recovery and replay completed;
independent Java AFS readback returned the expected replacement bytes. No business
request was resubmitted.

Native search authorization and readiness passed in 154.72 seconds
(`artifacts/t109-search-authorization-second.log`). The fixture pauses only its
background scheduling and invokes the unchanged production projection worker in
bounded steps. Private native ID enumeration plus direct authorized HTTP reads
provide the independent expected record set. Revoked workspace access, hidden
reference targets and an intentionally corrupted derived candidate never leak
identities or counts. A queued mutation does not enter the index; its durable
publication barrier makes search unavailable until completion, after which exactly
one projected record appears. Java ownership makes the generation unavailable;
returning to OpenMIS reports rebuilding while direct identifier reads work, then
publishes a new complete generation. The first run's assumption that unfiltered
HTTP listings bypass indexing was incorrect; that failed run remains retained and
the corrected oracle uses direct reads. The fixture returned to Java generation 118.

The first substantive file lifecycle run independently matched Java AFS after all
ten public mutation steps and exercised the reverse Java-edit → OpenMIS direction,
but its final unrelated-state assertion failed. The complete contract therefore
remains failed (`artifacts/t109-native-lifecycle-second.log`); its intermediate
observations are retained under `files-2371050-1798574393445683156`. Writer cleanup
completed and Java generation 142 was admitted. A smaller handover probe now
retains full before/after preservation snapshots to identify the difference before
the lifecycle case is repeated. An earlier launch was refused by the scenario lock
while the search fixture was still finishing; it did not enter a native generation.
Snapshot, denial and remaining browser drivers are being implemented, and are not
yet passing evidence. Full `make check` passed 282 Rust and 818 Python tests after
these additions (`artifacts/t109-search-lifecycle-check.log`).

The diagnostic handover reproduced the preservation difference: three fencing
sentinel files were created outside the configured native committed root. Native
tables, history and storage references were unchanged. The comparison now uses the
configured committed root and exact native catalog locations for the deliberately
modified owners; it does not exclude arbitrary matching path components. Full raw
snapshots retain the private probes for audit. Three regression tests pass, including
rejection of a changed native file with a probe-like name and an unrelated path
containing the owner ID. A read-only recheck of the retained diagnostic snapshots
passes (`artifacts/t109-retained-preservation-scope-check.log`); both original runs
remain failed. The complete lifecycle contract is being rerun with the correction.

The corrected complete lifecycle contract passed on its next run
(`artifacts/t109-native-lifecycle-third.log`, 661.25 seconds). All ten intermediate
mutations matched independent Java AFS reads, the Java edit returned correctly to
OpenMIS, and the final native-record/history/storage-reference/unrelated-file
preservation checks passed. The fixture returned to Java generation 170; the two
earlier failed attempts remain retained. Progress now records 27 passing native
cases. All remaining file/browser drivers are implemented but still require their
native runs. Python checks pass 821 tests with 56 external-service checks excluded;
Python formatting, lint and configured type checks also pass. Snapshot handover
validation is running next.

The remaining native browser cases now have real-response drivers for typed
navigation, index states, dataset/attachment panels and keyboard/zoom workflows.
The availability setup uses newly registered datasets and reversible retained-byte
faults, with Java-updated archived metadata; it does not qualify an archive backend.
The story collector requires all 35 named native cases and verifies selected
report/log digests. Six collector regression tests pass, and a collection attempt
correctly refused the eight cases still missing passing evidence. The latest
Python run passes 827 tests (`artifacts/t109-python-file-collector.log`), with
formatting and lint also passing. No story acceptance artifact was emitted.

The complete native snapshot contract passed
(`artifacts/t109-native-snapshots-first.log`, 463.42 seconds). Independent Java reads
matched pinned originals after replacement, relocation, trash, an unsupported
version-purge attempt and a Java edit. Group retirement returned 404 for the removed
group while preserving another group's bytes. Whole-file purge left its manifest
readable and returned 503 for unavailable pinned bytes, without substituting current
content. Native preservation passed and the fixture returned to Java generation
186. Progress records 28 passing native cases; dataset-availability validation is
running next.

T109 remains unchecked. Seven required cases still lack a passing complete run:
native dataset availability and mutation denials, four browser workflows, and the
fresh 10 GiB interrupted transfer with concurrent interaction and memory observations.
No US4 acceptance or full compatibility certification is claimed.

The first native dataset-availability attempt failed during its initial handover
(`artifacts/t109-native-distinction-first.log`), before archive/missing-byte faults
were injected. Physical dataset assembly left three unclaimed temporary file
copies, so the controller correctly refused Java admission. With all native writer
roles disabled and writer containers retired, those exact inode/digest-checked
copies were retained outside staging; native records, history, committed bytes,
accepted chunks and journals were verified unchanged. The production controller
then admitted Java generation 188 (`artifacts/t109-distinction-retained-187-handover-second.log`).
The failed scenario remains failed. Assembly now takes exclusive ownership of fresh
temporary inputs and removes them only after the complete dataset tree is verified
and synced. Generic reusable staging capabilities and accepted chunks are retained.
The storage participant suite passes 34 tests, including successful consumption and
changed-input refusal; chunk streaming passes six tests and physical registration
passes seven tests in isolated database copies. Broader checks and a native retry
are pending.

The full checks after the assembly fix pass: 282 Rust tests and 827 Python tests,
plus formatting, architecture/contracts, all-target lint and configured type checks
(`artifacts/t109-assembled-full-check.log`). The isolated native AFS transfer suite
also passes all 19 tests. The optimized executable is being rebuilt for native
validation; these component results do not convert the earlier failed availability
scenario into passing evidence.

The optimized native retry passed the previously blocked initial handover and
admitted Java generation 190. It then failed an oracle assumption: the native DSS
returns HTTP 200 with an HTML error page for a missing file. That actual response
is now distinguished from successful bytes, with transport status and error body
retained separately. A regression test passes. The second scenario remains failed
(`artifacts/t109-native-distinction-second.log`); its retained-byte faults were
restored and no Rust writer remains. A third complete run is in progress.

The third complete dataset-availability contract passed in 406.86 seconds
(`artifacts/t109-native-distinction-third.log`). Native and OpenMIS observations
agree for available physical data, missing bytes, archived data, linked datasets,
container datasets, mutable files and directories. All six immutable-file mutations
were rejected with unchanged native rows, history and bytes. Both retained-byte
faults were restored, final preservation passed, and Java generation 196 was
admitted. This independently verifies the owned assembly cleanup across real
handover. Progress now records 29 passing native cases; general mutable-file
denials, four browser cases and the fresh 10 GiB workload remain.

The full mutable-file denial contract passed in 457.33 seconds
(`artifacts/t109-native-denials-first.log`). Observer writes, hidden owners, revoked
access, cross-owner moves, stale revisions, directory cycles, path escapes, name
conflicts, unsupported version purges and symlink escapes all preserved native rows,
history and bytes. Queued conflicts retained their actual 202 transport and final
412/409 outcomes. The external symlink target remained unchanged. Final preservation
and controller handover passed; Java generation 198 is active. Progress records
30 passing native cases. Four browser cases and the fresh 10 GiB workload remain.

The first native browser search run exposed a production UI route mismatch:
the UI posted to `/api/v1/entities/search`, while the contract and server expose
`/api/v1/search`. The failed run is retained
(`artifacts/t109-browser-search-navigation-first.log`) and Java generation 200 was
admitted on cleanup. The transport is corrected. Its regression now derives the
expected route from the published OpenAPI operation rather than repeating the
implementation's literal; it failed before the fix and passes afterward. All 43 UI
foundation tests and UI Clippy pass. Browser observers and controlled fixtures use
the public route; rebuilding and complete native retry are pending.

The rebuilt UI passes all four controlled browser search tests and the complete
native navigation contract (`artifacts/t109-browser-search-navigation-second.log`,
159.61 seconds). It filters on the exact integer 9007199254740993, pages through
26 authorized objects, excludes the hidden object, follows an actual relationship
and returns with filter, sort, cursor and selection intact. Browser errors and
external requests are empty; replies were forwarded from the real service. Java
generation 202 is active. Progress records 31 passing native cases.

The complete native browser search-state contract passed
(`artifacts/t109-browser-search-states-first.log`). It observes actual loading,
rebuilding, durable-publication unavailability, complete empty results and stale
cursors after writer handover. Direct identifier lookup works during rebuilding,
recovery controls operate, and restarting preserves the user's filter. The fixture
returned to Java generation 206. Progress records 32 passing native cases; file
panels, keyboard/zoom workflows and the fresh 10 GiB workload remain.

The first native file-panel run observed correct availability panels and created
a snapshot successfully, but its driver timed out clicking a refresh button that
automatic receipt polling had already removed. The actual UI showed “Snapshot
created” and the pinned manifest. The test now waits for the editor to unlock
through normal polling rather than clicking that transient control. The failed run
remains retained (`artifacts/t109-browser-file-panels-first.log`), missing-byte faults
were restored and Java generation 210 was admitted. A complete retry is running.

The second file-panel attempt passed snapshot creation, replacement, rename, move,
copy and trash, then exposed a driver assumption about trash navigation. Native
trash retains the directory hierarchy, so the file was correctly listed under a
trashed directory rather than at the root. The driver now follows bounded public
parent identifiers in the selected active/trash view. The failed run is retained
(`artifacts/t109-browser-file-panels-second.log`); fault restoration and Java
generation 214 handover completed. A third complete run is in progress.

The third file-panel run completed all six UI mutations through restore, then
Chromium cancelled the browser-manager download before it reached the intercepted
HTTPS transport. This is retained as a failed complete case
(`artifacts/t109-browser-file-panels-third.log`); Java generation 218 was admitted.
A small isolated browser test reproduced the failure. A loopback TLS forwarder now
streams actual authenticated upstream bytes for downloads that bypass interception,
retaining the configured origin and trusting only the generated fixture certificate's
public-key pin. It does not rewrite application links or fabricate API responses.
The isolated download test passes with exact saved-byte comparison. A fourth native
file-panel run is pending with this transport; keyboard downloads will use it too.

The fourth complete file-panel contract passed in 206.82 seconds
(`artifacts/t109-browser-file-panels-fourth.log`). Real availability panels, mutable
file/directory views, history, rename/move/copy/trash/restore, snapshot creation and
group retirement all passed. Chromium saved the original 1 MiB pinned content
after replacement; independent SHA-256 matched the source, and the real loopback
TLS download record reports HTTP 200 with identical bytes and no transport errors.
Fault restoration and final handover completed; Java generation 222 is active.
Progress records 33 passing native cases. Keyboard/zoom and the fresh 10 GiB
workload remain before story collection.

The full native keyboard/zoom contract passed in 180.82 seconds
(`artifacts/t109-browser-accessibility-first.log`). All ten keyboard actions report
zero pointer activations; every measured screen retains actual 200% zoom without
unlabelled or horizontally clipped controls. Error-summary focus, linked fields,
visible focus and long Unicode paths pass. Chromium saved original snapshot bytes;
a dropped chunk acknowledgement resumed without resending the accepted chunk,
publication completed, and a second transfer cancelled before publication. Java
generation 224 is active. Progress records 34 passing required cases. Only the fresh
10 GiB workload remains before story collection; full checks and a current optimized
build are running before its memory measurement.

The pre-large-workload full check passed (282 Rust tests and 828 Python tests; 57 fixture integration tests excluded), and the optimized xtask build succeeded. Logs: `artifacts/t109-before-large-full-check.log` and `artifacts/t109-before-large-release-build.log`. The fresh 10 GiB case is running as `t109-large-second`; T109 remains open pending that result and collection of all 35 required cases.

The second 10 GiB attempt successfully resumed and published all 1,280 chunks. It was deliberately interrupted during the public download to address measured streaming overhead: full session/native authorization was being repeated for each 64 KiB output frame. The diagnostic remains failed (`KeyboardInterrupt`), with its evidence retained; it is not selected for acceptance. Cleanup handed the isolated installation back to Java generation 226 with no retained Rust writer or handover failure. The 490-second observation recorded 1,663 successful concurrent requests, 13 expected service-restart observations, and 596,242,432 bytes peak aggregate process RSS. Work continues on bounded HTTP output frames and revocation tests before a fresh large run.

The bounded-download change now assembles at most 1 MiB per HTTP frame from unchanged 64 KiB positional storage reads. Current session, native permission and publication checks surround each frame; a failed check discards buffered bytes. Storage identity checks, file lifetime, stream slots, pinned-inode behavior and backpressure remain enforced. The enlarged native regression first failed on the old 64 KiB frame and then passed. Three frame/range unit tests, all 19 AFS transfer integration tests, and the copied-storage/native-read-only dataset HTTP test passed. The full check and optimized build are running before repeating live partial-publication and 10 GiB evidence.

The bounded-frame optimized build (`8380a0055cd31a35ff459b43afd9b63ab2634e45a61397eaa6d16733e59497b9`) passed the full checks (284 Rust, 828 Python) and the repeated C12 native partial-publication case in 248.52 seconds (`artifacts/t109-partial-download-frames.log`). Original live-stream and retained-snapshot bytes matched, recovered new bytes matched, and native readback/preservation passed after Rust generation 227, recovery 228 and Java 229. The prior passing C12 selection is retained under superseded evidence. The fresh measured `t109-large-third` workload is now running.

The third 10 GiB attempt completed upload/resume/publication, full public download checksum, cancellation and handover to Java 231, but the first native 8 MiB read failed with HTTP 400. Read-only probes confirmed native AFS `OutOfMemoryError` at its 384 MiB direct-buffer limit (64 KiB and 1 MiB reads succeeded). The run remains failed and retained. The isolated AFS launch configuration now has explicit 1 GiB heap/direct budgets and two active processors, to take effect at the next ordinary controller-managed Java activation; compiled reference code is unchanged. A smoke handover is running before bounded native read probes and a fresh large run. Retained fixture content is preserved; its aggregate snapshot budget is explicitly raised to 128 GiB independently of the unchanged 16 GiB per-file limit.

The AFS resource activation reached Java generation 233 with the configured flags verified from the actual JVM. A read-only probe passed 131 independent 8 MiB reads, including 0, 5 GiB and final-block offsets. The diagnostic smoke had failed an unrelated first-page search assumption after more than 100 retained records; its new exact-ID query is being validated by a fresh native smoke, followed conditionally by `t109-large-fourth`. Updated Python checks pass (828 tests). The interrupted native readback and failed smoke reports remain failed; no acceptance entries were fabricated or replaced by diagnostic probes.

## T109 completed native search and file acceptance

The US4 collector validated all 35 required native reports and their recorded source,
executable and log hashes, then wrote `artifacts/acceptance/us4.json`. Its input is the
immutable `artifacts/t109-validation-input.json`; the separate progress file now marks
T109 complete. Each case retains the build actually tested. Failed attempts and
superseded passing reports remain available and are not represented as passing runs.

The final `t109-large-fourth` case used optimized executable
`8380a0055cd31a35ff459b43afd9b63ab2634e45a61397eaa6d16733e59497b9`.
It rejected a truncated chunk, retained the first 16 accepted chunks across a service
restart, resent none of them, published all 1,280 chunks, cancelled another transfer
without publication, and verified all 10,737,418,240 bytes through both the public API
and native AFS. Both returned SHA256
`d93ef4d9656f2243ca8e21018e968b99404ba3eb403b4f16d4f12b3777a3e843`.
Upload including restart took 199.31 s, publication 31.00 s, public readback 185.89 s,
and native readback 144.74 s. The exclusive transition was Java 235 → Rust 236 →
Java 237. Native schemas remained unchanged.

The run recorded 1,433 successful concurrent requests, one connection reset during
the forced restart and 13 service-restart observations. All 671 stable resumed-upload
requests and all 639 stable download requests succeeded. Whole-process aggregate RSS
peaked at 594,849,792 bytes; the all-attempt interaction p95 was 65.62 ms. These are
observations of this fixture, not isolated per-stream allocation proof or the full
T143 workload. The explicit native AFS JVM resource profile and its verification are
retained in `artifacts/t109-afs-resource-profile.json` and
`artifacts/t109-native-large-read-capacity-probe.json`.

The full checks passed with 284 Rust tests and 828 Python tests (57 fixture integration
tests excluded from that default run). Focused native tests also passed: 19 AFS
transfer integration tests, the dataset HTTP streaming test, repeated C12 live-stream
recovery and the updated smoke case. The completed matrix includes native lifecycle,
snapshots, denied actions, recovery/fencing, typed search/cursors/authorization, actual
browser workflows, and keyboard/200% zoom checks. Complete SDK/desktop parity,
archive-backend operation, production load qualification and final compatibility
certification remain with their later tasks; this story does not certify T150.


## T110–T111 collaboration test definitions

Added four native/public-HTTP collaboration cases and five shared-UI cases, with
explicit checks for two actors, full revisions, same-key replay, revocation,
reconciliation, history attribution and lifecycle handback. The harness requires
private fixture settings, measured evidence, unchanged native schemas and unrelated
state, and no fabricated UI replies. Both targets are registered in `test-integration`.

Compilation and Clippy passed (`artifacts/t110-t111-test-build.log` and
`artifacts/t110-t111-clippy.log`). The initial executions fail because the native
collaboration command and UI suite are not implemented yet; evidence is in
`artifacts/t110-t111-missing-runner.log` and `artifacts/t111-missing-runner.log`.
Those CLI-boundary checks used the existing files settings path only to reach the
missing-command error; no native scenario or collaboration behavior ran. These are
completed test-definition tasks, not US5 acceptance. T112–T116 remain open.


## T112 locked canonical revisions and conflict precedence

Mutation and lifecycle validation now reads through the retained native transaction,
including relationship removal. Full record revisions include bounded native edge
state and incoming object references, with timezone-normalized timestamps and no
exposure of related identifiers. Reference-property writes and record creation publish
all affected reference targets. Stale revisions are rejected before current-state
protection guards, while fresh revisions still enforce those guards. HTTP admission
continues to require If-Match, look up retained same-key intent before new validation,
and expose actual worker failures through Operation problems.

Five isolated native regressions pass (`artifacts/t112-preconditions-final.log`);
the original four failed against the earlier behavior (`artifacts/t112-preconditions-red.log`).
The committed native organization/research/movement/relationship/lifecycle suite and
public command dispatcher/replay suite pass on fresh copies of all three databases
(`artifacts/t112-native-results-fourth.json`). Earlier fixture/test failures remain
recorded: copied database names now come from the supplied settings, parent protection
tests observe their changed transaction revision, and repeated deletion distinguishes
an old revision (412) from a fresh revision in an incompatible state (409).
No reference database was written and the copied databases have no unresolved prepared
transactions. The required full checks passed: 284 Rust tests and 828 Python tests,
with 57 external Python integration tests excluded (`artifacts/t112-full-check-final.log`).
This is adapter/dispatch regression evidence; US5 browser/native handback acceptance
remains T116. T113 history/lifecycle presentation is active.


## T113 native history and lifecycle presentation

Record history now renders the recorded native property, relationship and content-copy
intervals, preserves exact large integers, null/empty values and nullable authors, and
keeps redacted related identifiers and annotations hidden. Missing stored-value members
produce an explicit unavailable message rather than an invented null. History paging and
failed refreshes cannot keep earlier unauthorized entries visible.

Record lifecycle actions require explicit confirmation of native deletion-batch,
permanent workspace deletion and backend-dependent archive consequences. Requests retain
the exact revision/key after lost replies. Only a completed matching typed result reports
success; pending, failed, pruned or mismatched results do not. Archive no-ops show the actual
returned availability. Completed actions reload the record and history.

The controlled browser regression failed against the earlier bundle as expected
(`artifacts/t113-browser-red-second.log`). All three new browser cases and 13 existing
file/form browser cases pass (`artifacts/t113-browser-green-first.log`,
`artifacts/t113-browser-regression.log`), including real dropped HTTP replies, pending and
failed operations, exact replay, restore, paging, revocation and 200% zoom. These use
controlled API responses and are not native US5 acceptance. The initial browser attempt
was missing its reference manifest; its setup failure is retained separately.

The full checks pass with 291 Rust tests and 828 Python tests (60 external Python tests
excluded), including 50 UI foundation tests (`artifacts/t113-full-check-second.log`).
The first full run caught an oversized result enum, now boxed; an added transport test
initially supplied a too-short test request key, now corrected to match the public contract.
T112's real HTTP admission/replay case also passed (`artifacts/t112-http-results.json`).
T114 explicit reconciliation and access revalidation is active; T116 retains native/browser
US5 acceptance and delete/restore handback.


## T114 explicit reconciliation and access changes

Research-record and space/project editors now stop after a definitive conflict and offer
an explicit reload-and-compare step. Every retained change requires a local/latest choice;
continuing only prepares a fresh form. Saving uses the observed current revision and a new
request key. Untouched fields retain newer server values, and absent, null and empty text
remain distinct. Same-intent retries remain locked while a mutation is unresolved.

Reloads use current definitions and recheck reference and destination access. Hidden,
noneditable, removed and incompatible fields, plus unavailable reference targets, cannot
carry local input into the new form. Temporary reload failures retain input only in memory
and keep it hidden until verification succeeds. Denied reads clear it. A denied operation
poll clears the editor and directs the user to Operations without implying rollback.
Record-level history/receipt access errors clear dependent record views. Session and owner
cleanup prevents late responses from restoring a former editor; no persistent browser draft
storage was added. Page loading, pure reconciliation, workspace rules and view rendering
are separate modules.

All four original controlled browser regressions failed against the earlier UI
(`artifacts/t114-browser-red.log`). The final behavior bundle passes all 23 affected browser
cases: seven new reconciliation checks, three lifecycle/history checks and 13 existing
file/form checks (`artifacts/t114-browser-verified.log`). Visual review at 200% zoom found
oversized radio controls; their scoped layout was corrected, rebuilt and all ten affected
collaboration cases passed again (`artifacts/t114-browser-accessible.log`). The final bundle
is `artifacts/t114 browser reconciliation accessible ü`; screenshots are in
`artifacts/t114 accessible browser evidence ü`. Keyboard radio selection/confirmation and
absence of horizontal overflow were verified. This browser environment lacks CJK glyphs
for the synthetic Japanese label; text preservation passed, but complete font coverage
remains part of client-environment qualification.

Required checks pass: 296 Rust tests, including 55 UI foundation tests, and 828 Python tests
(67 external cases excluded; `artifacts/t114-full-check.log`). Native and WASM Clippy also
passed. These browser runs use controlled API responses; native collaboration, recovery,
Java handback and subsequent legacy edits remain T115–T116. T115 is active.
