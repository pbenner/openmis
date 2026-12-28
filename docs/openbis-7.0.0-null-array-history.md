# Native nullable-array history: resolved by a local openBIS patch

Observed 2026-12-28 against the original `7.0.0:1782999440:clean` build and fixed the
same day in the user-authorized local derivative
`openbis-7.0.0-openmis-null-array-history-1`. The original reproduction below is retained.
T054 remains incomplete; the fix does not relax acceptance requirements or authorize
production writes. Subsequent implementation phases have not started.

## Native-only reproduction

1. Through the native Java API, create an object with an `ARRAY_STRING` property
   containing `["", null]`.
2. Read its properties and history: the request succeeds.
3. Through the native Java API, replace that value with `["native-only update"]`.
4. Read the current properties without history: the request succeeds.
5. Request the same object with history: the native API returns a
   `java.lang.RuntimeException` caused by `java.lang.NullPointerException` in
   `HistoryPropertyRecordDataObjectBinding.convertToArray`, line 65.

The reproduction uses only native Java operations on its newly created object.
Its research record was subsequently deleted and deletion confirmed through Java.
Native history rows, requests without session tokens, replies, stack trace and the
exact executed probe source are preserved in
[observation.json](<../artifacts/fixtures/native cycle prepared ü/evidence/native-null-array-history/observation.json>).
The reusable probe is [native_null_history_probe.py](../tools/native_null_history_probe.py).
The installed server JAR remains checksum-identical to the downloaded release:

```text
server-application-server-7.0.0+1782999440.jar
a44883f0dc2fb8805c4b5816eae4948ea4826c91ce61314733a5eac54c591e5c
```

The captured [bytecode inspection](<../artifacts/fixtures/native cycle prepared ü/evidence/native-null-array-history/history-array-binding.javap.txt>)
shows the array history reader applying its element converter to every element without
a null-element guard. No native binary, schema, stored value or historical interval was
changed to hide the failure. Only `ARRAY_STRING` was reproduced here; other array kinds
must be verified separately before making a broader claim.

## What passed before the blocker

The physical copy retains the native catalog unchanged. Read-only Rust observations
matched 21 native records, 56 history intervals, definitions, relationships and four
files. Separate preservation measurements covered 68 native tables and 60 sequences.

Rust then created seven records spanning all five kinds, performed updates, links,
unlinking, trash/restore and an idempotent retry. Seven denied operations left their
observed records and history unchanged. Actual physical retirement fenced its role
across the three native databases and removed its worker containers; a retired
descendant's held descriptor could no longer write. Java subsequently read all 28
records with matching identifiers, values, relationships, attribution and history.

A later native edit moved the nullable array into history and triggered the failure
above. Read-only Rust still observed all 29 retained records and 104 history intervals,
including the native edits. This is partial differential evidence, not a passing
bidirectional cycle. The test control store's generation setup is explicitly distinct
from a successful product-controller activation.

The original 21 records' research values and history remain intact. Preservation records
retain the changed OpenMIS revision tokens (which include the publication epoch) and
the native DSS access timestamp advanced by native downloads. Dataset bytes and all
three native schemas remain unchanged. The native maintenance marker is inventoried
separately. Full measurements are linked by
[the archived partial US1 report](../artifacts/acceptance/t054-resume-original/us1.json).

## Implemented resolution

The user explicitly authorized fixing the local openBIS version. The patched reader
preserves null array elements before applying the existing element converters.
Only its private `convertToArray` method is replaced. Both runtime JAR copies in the
isolated cycle fixture were updated during a maintenance restart. Original JAR backups,
the downloaded tarball and the independent original reference instance remain intact.
The schemas, stored history and dataset bytes were unchanged by installation.

```text
Patched server JAR SHA-256:
8188c218ef15941af5992c7d7dedf018ba3bff0bc8c4e93de71c4ca6c6d70cab
```

The public Java binding regression changes from 10 passing / 8 failing checks to
18 passing checks. Native API create/update/history/read/cleanup checks pass for all
four array types. Empty strings, nulls, Unicode, large integers and timestamps retain
their meaning. Two builds produced identical JAR bytes. The formerly failing object
now loads with history, and that history matches Rust.

Build/apply instructions and source are in the
[patch directory](../references/openbis/patches/null-array-history/README.md).
The [patch manifest](../fixtures/manifests/openbis-7.0.0-null-array-history.json) and
distinct candidate profile bind the modified artifact. Original observations and
profiles remain valid only for the unpatched artifact; no existing receipt is reused
as patched compatibility qualification.

The complete native capture now succeeds. The wider differential check also exposed
a separate presentation difference: Java omits ten collection relationship intervals
whose probe objects were purged, while Rust preserves those native database intervals.
Both outputs are retained in
[the differential result](../artifacts/openbis-null-history-patch/full-differential/result.json).
T054 subsequently reconciled this presentation difference using exact independent SQL
evidence while retaining every stored interval. All nine story groups and 30 native
cases now pass on a freshly prepared patched fixture, including authorization,
unsupported installations, physical handover and repeated bidirectional cycles.
The [current US1 receipt](../artifacts/acceptance/us1.json) links the measured
`native.records` profile and ordinary controller activation in both directions.
Full product compatibility remains a later gate. No upstream issue or message was sent.
