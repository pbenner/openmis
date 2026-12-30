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
