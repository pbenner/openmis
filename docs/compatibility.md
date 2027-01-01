# Compatibility status

**No complete compatibility profile is certified yet.** The required candidate is
`openbis-7.0.0-openmis-null-array-history-1`. Performance, observed usability, final
accessibility/relocation and production assembly gates remain incomplete. The
`fixtures/manifests/supported.json` release declaration may be published only after
T150 verifies all required evidence. openBIS 7.1.0 remains deferred.

## Exact candidate identity

The baseline is `openbis-release-7.0.0+1782999440.tar.gz`, with its upstream digest
pinned in [sources.lock.json](../references/openbis/sources.lock.json). The required
[null-array history patch](../fixtures/manifests/openbis-7.0.0-null-array-history.json)
has an exact patch ID, source/build manifest and effective patched artifacts. Each
native fixture verifies installed JAR identities before new acceptance work. An
upstream release name or unpatched receipt cannot qualify the effective build.

The [patched candidate profile](../fixtures/openbis-7.0.0/compatibility-profile.patched.json)
and [runtime manifest](../fixtures/manifests/openbis-7.0.0-runtime.json) bind runtime,
schema/storage and adapter expectations. The reference uses PostgreSQL 18.7 and
pinned Java/container inputs. Retain actual collector observations alongside those
expectations; copying a manifest does not prove an installed match. Bundled sources,
installer and independent native observations establish the recorded provenance.
A complete upstream source checkout is not an additional release gate.

## Review of reported 7.0.0 defects

On 2027-01-01 we checked reports about the [early-access release](https://community.openbis.ch/t/openbis-7-0-0-early-access-release/662)
against OpenMIS. We verified the two [pinned archive hashes](../references/openbis/sources.lock.json)
and compared the bundled Java API, Python and JavaScript sources from July 2
and December 14. The later bundle was used only to identify changes worth
checking. The [published changelog](https://openbis.readthedocs.io/en/7.x/system-documentation/changelog/CHANGELOG.html)
available for this review did not give a complete list of subsequent fixes.

No nonempty Python, JavaScript or Java source file under the tracked `python/`
and `crates/` trees matched a whole upstream 7.0.0 client/API file byte for
byte. That comparison cannot detect translated logic, partial copies or defects
in the shared native schema. The following checks test behavior separately.

| Report or risk | OpenMIS result |
| --- | --- |
| [Proxy adds a media-type parameter](https://community.openbis.ch/t/bugs-in-clients-7-0/665/9) | **Reproduced and fixed.** The upstream report concerns text responses. Our shared browser/desktop check rejected a binary response with an added charset, preventing resume. [Chromium](../tests/ui/test_transfers_browser.py) now verifies the resumed file and checksum. Rust and Python SDKs also accept case and whitespace variations. Wrong types and ambiguous lists still fail. |
| [Dynamic script and unique assignment](https://community.openbis.ch/t/dynamic-property-assignment-fails-when-unique-true-in-openbis-7-0-0/670) | **Unsupported.** The [metadata writer](../crates/compatibility/src/openbis_7_0/model_mutations/fields.rs) rejects dynamic assignments before allocating IDs. [Record validation](../crates/domain/src/metadata/validation.rs) also blocks writes against these scripts. The upstream Java defect can still affect direct Java administration. |
| [Null array members in history](openbis-7.0.0-null-array-history.md) | **Existing patch still required.** Rerunning the [Java regression](../references/openbis/patches/null-array-history/HistoryArrayRegression.java) gave 8 failures out of 18 on the original JAR and none on the patched JAR. The [Rust decoder](../crates/compatibility/src/openbis_7_0/history/query.rs) preserves null positions in all four array types. We rechecked the earlier native comparisons for both initial and updated values. |
| [Split multi-value IDs and repeated references](https://community.openbis.ch/t/bugs-in-clients-7-0/665) | The [Python round trip](../tests/contracts/python/test_sdk_models.py) preserves complete identifiers, including `"0"`, repeated targets, empty strings and null array members. OpenMIS uses explicit entity references without the upstream JavaScript object-graph codec. |
| [Unexpected prefix matches](https://community.openbis.ch/t/bugs-in-clients-7-0/665) | The [type filter](../crates/server/src/search/tests.rs) distinguishes `DEVICE_PART` from `DEVICE_PART_INSTANCE`. Free text matches substrings. This exercises the OpenMIS entity filter. The pyBIS type-group API is separate. |
| [Overlapping role assignments](https://community.openbis.ch/t/bugs-in-clients-7-0/665/8) | Upstream clarified that grants are additive. The [authorization tests](../crates/domain/src/authorization.rs) cover both grant orders and both directions. Project-only privileges do not extend to sibling projects. |
| [Parent metadata and missing deletion IDs](https://community.openbis.ch/t/bugs-in-clients-7-0/665) | Code inspection found different paths. The [definition reader](../crates/compatibility/src/openbis_7_0/definitions.rs) reads the parent flag as a boolean. The [Python client](../python/openmis/src/openmis/client.py) returns an operation for deletion and has no pyBIS confirmation call that dereferences a nullable deletion ID. |
| [Collection reads exhaust the Java heap via pyBIS](https://community.openbis.ch/t/7-0-0-openbis-pybis-out-of-memory-bug/697) | OpenMIS reads a single collection using its own HTTP client. Both [Python clients](../tests/contracts/python/test_sdk.py) stop at their response budget with and without a declared length. This checks the client limit only. Server memory under arbitrary workloads remains outside this test. |

The two bundles differ in how pyBIS appends whole sample IDs, matches type
groups, spells the parent metadata attribute and handles a missing deletion ID.
These differences guided the review. No upstream code or database changes
were imported.

The browser tests used the compiled UI with controlled HTTP responses. The
Java binding checks ran locally. The earlier native database comparisons were
verified from their recorded hashes and results. This review did not repeat the
full deployment matrix or inspect every upstream server implementation.

## Evidence scope

[Implementation status](../specs/001-openmis-foundation/implementation-status.md) links
actual receipts for native records/history/relationships, governed metadata, guided
forms, search/files, handover/recovery, graphical workflows, all 96 public operations
on four SDK clients and four-API recovery. Each result applies to its exact tested
fixture and artifacts. It does not certify performance on another installation.

The ordinary server executable still rejects write admission and omits native mutation
handlers. Writable tests use explicit service assembly in isolated fenced fixtures.
That difference remains a release blocker even when underlying services pass their
tests. See [operations](operations.md).

## Unsupported and blocking states

Unknown release/runtime/schema/storage identity, missing patch, unresolved native
behavior, unknown storage bindings or altered stored references block write qualification.
OpenMIS adds no native schema migrations/indexes and does not convert the existing
database or committed file layout. Identifiers and stored references must survive
round trips unchanged.

Mixed Java/OpenMIS writers, unmanaged mutators, missing physical retirement proof,
unaccounted privileged roles, pending queues/journals, unresolved prepared work or
unavailable recovery participants block ownership transfer. Timeouts and submitted
receipts cannot override those conditions.

Only measured storage behavior is in scope. Preserving archive references does not
qualify archive execution; HDF virtual-content expansion and optional backends remain
unsupported by these checks. Unknown programs/validators, incompatible metadata changes
and missing external definitions remain blockers. Native mobile clients, offline editing
and automated workflow execution are outside this feature.

## Completing qualification

Keep unrun/failed/passed outcomes for every FR/NFR/SC, C01–C17, G01–G14, Q01–Q08 and
operation/client case. Full performance must use exact profiles and record hardware,
network and cold/warm conditions. The user currently authorizes local diagnostics;
the reference deployment is unavailable. Usability requires actual observed participants,
who still need scheduling. Final deployment tests require identical built artifacts
on two isolated installations with different roots/endpoints and read-only resources.

Only after all gates pass may the final report and supported profile bind the upstream
digest, patch ID/manifest, effective server digest, exact runtime/schema/storage/adapter
identities, provenance and documented limitations. Missing evidence remains incomplete.
See [assessment](compatibility-assessment.md), [native scenarios](native-compatibility-scenarios.md)
and [patch notes](openbis-7.0.0-null-array-history.md) for existing checks.
