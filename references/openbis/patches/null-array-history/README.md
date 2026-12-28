# openBIS 7.0.0 local history fix

Patch ID: `openbis-7.0.0-openmis-null-array-history-1`.
The user authorized this local reference change on 2026-12-28. It fixes a null-element
dereference when the native history reader converts PostgreSQL arrays. Null arrays,
empty arrays, null elements, element order and non-null conversion retain their meanings.
The database schema and stored historical values are unchanged.

The downloaded tarball and original reference instance remain unmodified. The local
cycle fixture uses the patched JAR in both its AS and DSS library copies. This is a
local derivative, not an upstream release or a claim that upstream 7.0.0 has been fixed.
Its unchanged native build string must always be interpreted together with the JAR
digest and this patch ID. See the [patch manifest](../../../../fixtures/manifests/openbis-7.0.0-null-array-history.json).

## Source and build

The release contains the compiled server class, but no verified complete server source
tree. `HistoryPropertyRecordDataObjectBinding.java` is a **method donor**, not a full
replacement class. It implements the null-safe conversion loop. `PatchHistoryArrays`
merges exactly that private method into the checksum-pinned original class using the
ASM 9.9.1 library already shipped in the release. All original public methods, original
element converters and every other JAR entry are retained. The donor class itself must
never be placed on the application's class path.

Build with explicit absolute paths to the upstream JAR, installed libraries, Java 21
JDK, this source directory and a fresh output directory:

```bash
uv run --frozen python tools/patch_openbis_history.py \
  --original "$OPENBIS_UPSTREAM_JAR" \
  --libraries "$OPENBIS_LIBRARY_DIR" \
  --jdk "$OPENBIS_JDK_DIR" \
  --patch-directory "$OPENBIS_PATCH_SOURCE_DIR" \
  --output "$OPENBIS_PATCH_OUTPUT_DIR"
```

The tool rejects other upstream JARs, existing output directories and signed JARs.
It preserves the original, records source/compiler/library hashes, verifies that only
one class entry changed and runs the same public-binding regression against both
JARs. The original passes 10 checks and fails 8; the patch passes all 18. Two independent
builds produced identical patched JAR bytes.

## Apply to the isolated cycle fixture

```bash
uv run --frozen python tools/apply_openbis_history_patch.py \
  --fixture-config "$OPENBIS_CYCLE_CONFIG" \
  --patch-manifest "$OPENBIS_PATCH_BUILD_MANIFEST" \
  --catalog-queries "$OPENBIS_CATALOG_QUERIES" \
  --evidence "$OPENBIS_PATCH_INSTALL_EVIDENCE" \
  --fixture-only
```

This command accepts the explicitly prepared physical-copy fixture. It backs up the
original JAR, stops the three native workers, atomically replaces the two JAR copies,
restarts the same native generation and checks schema, stored history and dataset bytes.
It records each step. If interrupted, inspect that record and the actual workers before
resuming; rerunning the fresh-install command intentionally refuses an already changed
installation. The original JAR backups permit rollback with the workers stopped.

The candidate profile is
[compatibility-profile.patched.json](../../../../fixtures/openbis-7.0.0/compatibility-profile.patched.json).
Its exact artifact hash is distinct from the original profile, and its acceptance
receipts remain empty. A new measured patched installation observation is required for
future assessment; original observations must not be relabeled as patched.

## Verification

Native Java create/update/history/read/cleanup probes pass for `ARRAY_STRING`,
`ARRAY_INTEGER`, `ARRAY_REAL` and `ARRAY_TIMESTAMP`, including null elements, empty
strings, Unicode, large integers and timestamps. Both historical and current intervals
are checked. Native timestamp history uses a different textual format from live values;
the oracle compares exact timezone-aware values and retains both raw forms.

The previously failing object now loads successfully through the Java API and its
history matches Rust. The full retained native record capture succeeds. T054 still
needs its remaining acceptance work; a separate comparison difference for purged
relationship targets is recorded rather than discarded. This patch is not full OpenMIS
compatibility certification. Detailed local evidence is under
`artifacts/openbis-null-history-patch/`.
