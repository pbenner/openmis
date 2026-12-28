# openBIS implementation references

These references support implementation and testing of OpenMIS compatibility. The sole
initial target is openBIS 7.0.0. Use the downloaded release tarball, its bundled sources,
and its installer as the baseline. Its URL, publisher checksum and pinned SHA-256 are in
[sources.lock.json](sources.lock.json). Archives and extracted reference trees remain
excluded from version control. Version 7.1.0 is deferred.

For current implementation work, apply the user-authorized
[local nullable-array history patch](patches/null-array-history/README.md) to that
baseline. The original tarball remains unchanged. The patched server has its own
recorded digest and candidate profile; original fixture observations do not certify
the modified build.

## Verify the primary release bundle

Run from the OpenMIS workspace root:

```bash
.venv/bin/python tools/fetch_openbis_releases.py
```

The helper verifies cached active bundles against the pinned checksums, downloads missing
ones, and writes their inventory to `release-bundles.status.json`. Only the lock file's
`releases` list is active: initially 7.0.0. It does not execute upstream installer/build
scripts. Both bundles below were downloaded and checksum-verified from the release mirror;
the deferred 7.1.0 bundle is retained as an optional reference.

| Release bundle | Local file under `.downloads/` | Contents |
| --- | --- | --- |
| [7.0.0, July 2 build](https://mirror.openbis.ch/pub/release/7.x/2026-07-02-7.0.0/) | `openbis-release-7.0.0+1782999440.tar.gz` | Installer, Java API sources, Python/JavaScript client sources and Javadoc |
| [7.1.0, December 14 build](https://mirror.openbis.ch/pub/release/7.x/2026-12-14-7.1.0/) | `openbis-release-7.1.0+1797239915.tar.gz` | Optional installer, client/API packages and Javadoc; source completeness unverified |

The 7.0.0 release bundle **does contain source code**. Inspection of the nested API
packages found `openbis-java-api-sources-7.0.0.zip` with 3,377 Java entries (1,261 unique
source paths; repeated entries have identical contents), 65 Python
client files and 1,021 JavaScript client files. The Java sources ZIP is now also available
directly under `.downloads/`; its digest and origin are in [api-sources.json](api-sources.json).
These are the initial source references. The nested
`app/openbis-installer-7.0.0+1782999440.tar.gz` contains `openBIS-installer.jar` plus
launcher/configuration files. T009 inventoried all 62,277 JAR file entries and 2,683 files
in its seven service packs, retaining selected sources and license texts. The server WAR
also contains 1,197 SQL files. Complete
server/repository source coverage and equivalence to a Git tree remain unverified.

## Inspection tools and evidence

`tools/inspect_reference_archive.py` takes an archive, its expected SHA-256, an output
report, and optional member patterns/output directory. It hashes every file, rejects unsafe
paths/links, stages extraction and preserves changed local files. The explicit
`--separate-duplicates` mode stores each occurrence under its archive index; this is needed
for the installer JAR and API source ZIP. Sixteen regression tests cover these behaviors.

`tools/InspectOpenbisPacks.java` is a reference-only reader for the pinned IzPack format.
Compile it against the verified installer JAR and invoke it with the JAR path, expected
SHA-256 and a new output directory. It records pack/target names, sizes and digests, storing
payloads by index without interpreting installer paths or executing installation actions.
Its tab-separated output base64-encodes path fields. Java is needed only for these upstream
reference tools, not for the planned Rust application.

Inventories and extracted references are in `.downloads/inspected-7.0.0/`. Their digests
and coverage are recorded in [the source manifest](../../fixtures/manifests/openbis-7.0.0-source.json).
Java package provenance is in
[reference-inspection-tooling.json](../../fixtures/manifests/reference-inspection-tooling.json).

## Optional complete source references

A complete Git checkout or Software Heritage tree is supplementary. Do not wait for it
before inspecting the downloaded release or preparing the native reference installation.
Seek additional source for specific behavior that cannot be established from the bundle
and native observations. Missing required behavioral evidence still blocks the affected
capability and its compatibility claim.

The `commit` fields in sources.lock.json retain expected upstream tag identities for these
optional downloads. They do not prove which commit produced the release bundle. Keep a
verified build/source commit unknown until that association is established.

If the Git host recovers, the optional helper verifies commit identity, connectivity and
a clean tree, then publishes a detached checkout at `references/openbis/7.0.0/`:

```bash
.venv/bin/python tools/fetch_openbis_sources.py
.venv/bin/python tools/fetch_openbis_sources.py --verify-only
```

Interrupted fetches remain in `.pending/`; changed or mismatched checkouts are preserved
and rejected. `status.json` records this helper's observations, not compatibility evidence.

Software Heritage independently archives the expected
[7.0.0 source revision](https://archive.softwareheritage.org/api/1/revision/48c5cfca9c0b251828ba08535e542beb70f5c6e0/),
with directory identity `d336a82aecd26cbf4aeb25437997661341035fb8`. Its root inventory and
README, RELEASES and LICENSE are accessible; the downloaded individual files were checked
against their Git blob identifiers. A complete source archive was requested from its Vault
and is being prepared. No local full source tree is claimed. Check preparation and download
the snapshot once ready with:

```bash
.venv/bin/python tools/fetch_openbis_archived_source.py
```

The command returns exit status 75 while archive preparation is pending. The revision,
directory, request status and download URL are recorded in [software-heritage.json](software-heritage.json).
Once ready, the helper safely extracts the archive into `archived/7.0.0/` and verifies
the complete Git tree identity, including filenames, file modes and symbolic links,
before publishing it. Existing changed source trees are preserved and rejected.
Use `--verify-only` to recheck an extracted tree offline. These helper paths are covered
by local tests against Git-generated fixtures; the real upstream archive remains pending.
The deferred 7.1.0 revision returned HTTP 404 from Software Heritage; this does not block
the initial 7.0.0 implementation.

The official [openbis/openbis-app container repository](https://hub.docker.com/r/openbis/openbis-app)
also supplies 7.0.0 and 7.1.0 binary images. Observed image digests are recorded in
[container-images.json](container-images.json). These are runtime alternatives; their tags
do not establish source-commit identity or database compatibility. Images were not downloaded.

## Current setup status

The 2026-12-28 specification update selects the local 7.0.0 release bundle as the baseline.
At the last check, the ETH Git host was unreachable and the optional full source snapshot
was pending. Both release bundles and the confirmed 7.0.0 API/client sources were local.
OpenJDK 21 and Podman/crun tools are now extracted locally. Pinned Java and PostgreSQL
images passed isolated runtime probes. The native AS/DSS/AFS deployment now starts
through `xtask fixture prepare`; `fixture inspect` records three databases with observed
versions `213` (openBIS), `001` (messages), and `010` (path-info). See
[the fixture manifest](../../fixtures/manifests/openbis-7.0.0.json) and
[runner configuration](../../dev/README.md).
No unrelated source revision was substituted for the pinned target.

The documentation conflict is resolved from the actual bundle: its
`PostgreSQLDAOFactory.DEFAULT_VALID_VERSIONS` is `11 15 18`, and representative server
classes have Java class-file major 65 (Java 21). Use PostgreSQL 18, without overriding
the native version check. `BUILD-openbis.INFO` reports `7.0.0:1782999440:clean`.
The pinned probes verified Temurin 21.0.13.1+2 and PostgreSQL 18.7; see
[the runtime manifest](../../fixtures/manifests/openbis-7.0.0-runtime.json).

The local account has no subordinate UID/GID ranges. Runtime probes used workspace-local
VFS storage and an unprivileged nested user namespace to run PostgreSQL as its image's
service user. The native fixture uses the same explicit namespace mode; this does not
certify production filesystem ownership or fencing. The broader Compose profile still
needs its control/identity and coordination configuration. Java image pins execute the
mounted tarball contents, not a different
openBIS image build. PostgreSQL 18 uses a volume at `/var/lib/postgresql`.

## Reference installation and source inspection

Proceed from the checksum-verified 7.0.0 release bundle:

1. Inventory the bundled sources, installer JAR payload and configuration resources.
   Safely extract needed files, retain licenses, and record member digests and coverage
   gaps. Confirm Java and PostgreSQL versions from the installer/runtime requirements.
   Java 21 and PostgreSQL 18 are now verified runtime prerequisites for this artifact;
   record the exact image and patch versions from the runtime manifest.
2. Use the included installer; record its digest and observed build identity. Record
   verified source provenance separately, leaving the Git commit unknown if unverified.
   Follow the [upstream installation instructions](https://openbis.readthedocs.io/en/7.x/system-documentation/standalone/installation.html).
3. Keep all test configuration, databases, file stores and logs in separate per-release
   directories under `artifacts/reference-openbis/`. Use synthetic data, local credentials,
   and loopback-only ports. Do not initialize or upgrade an existing user database.
4. Start the reference installation and verify its version, API, database connectivity,
   and configured AS/DSS/AFS services before describing it as runnable.
5. Extract native database-version records and database structure, then verify write paths,
   history, authorization, validation and file lifecycle handling against native observations
   and available source/tests. Obtain supplementary source only for unresolved gaps.
   Record measured results in fixture manifests; do not infer them from filenames.

Release verification and a running openBIS instance are preparation steps. OpenMIS
compatibility still requires the round-trip and recovery tests in the
[compatibility contract](../../specs/001-openmis-foundation/contracts/compatibility.md).
