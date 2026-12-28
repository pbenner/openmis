# Native storage adapters

OpenMIS interprets the pinned openBIS 7.0.0 DSS/AFS layout using explicit datastore
and share bindings. A binding supplies a named committed-root capability and an
optional relative share prefix. The registered datastore UUID, share ID, stored
location and dataset code must agree. Locations are retained verbatim; the adapter
does not recreate hashed paths, choose a default share or use a checkout directory.
Root configuration and filesystem enforcement remain in the coordinator/platform
layer, outside the domain and native metadata adapter.

`StorageReader` checks the current principal and dataset scope in read-only
repeatable snapshots, takes publication permits for the dataset, owner query
domains, access/definitions, storage capability and optional path-info catalog,
then rechecks before returning anything. Missing and hidden roots share the query
boundary. Ineligible principals are rejected first. Deleted datasets are not
downloadable. Native internal types restrict edits; they do not prevent an
otherwise authorized file read.

The filesystem implementation uses verified directory descriptors, rejects
traversal, symlinks, unsupported hard links and mount/identity changes, and bounds
entries, bytes, descriptors, concurrency and deadlines. Directory inventory is
repeated under the permit to reject an unstable listing. Pagination binds the
principal, dataset, native inventory and publication revision. A scan exceeding
its configured budget fails explicitly instead of returning a partial inventory.
The initial adapter scans the bounded complete dataset per page; large-tree paging
and throughput have not yet been performance qualified.

Downloads inspect and hash a committed regular file, pin that inode, repeat native
metadata/index checks and finish publication before exposing the stream. Subsequent
chunks use bounded positional reads with version checks. Replacing the logical path
does not change an already pinned download. A stored opaque checksum is not
advertised as SHA-256; a download's SHA-256 comes from the inspected bytes.

## DSS, AFS and unavailable references

The path-info database is verified against its configured database/cluster identity
and native schema version `010`. Indexed files retain native IDs, parents, paths,
sizes, CRC bits, opaque checksums and timestamps. Native directory aggregate sizes
remain available in the low-level catalog; file listings use zero directory lengths,
matching the native API. Available DSS filesystem entries must agree with an
existing index on path, kind and file length. A missing index is explicitly marked
absent, never treated as proof of an empty unavailable dataset.

The observed AFS datasets have no path-info rows. Their live filesystem inventory
includes `.afs.snapshots` and `.afs.trash`. Components named exactly `.afs` are
private metadata and are excluded from listing and download, matching
`IOUtils.isAfsHiddenFile` in the verified transactional-filesystem JAR. Other
dotfiles are not implicitly hidden. Filesystem directory timestamps are currently
unspecified in the canonical listing; regular-file timestamps are retained.

Physical `AVAILABLE`/`LOCKED` records can be read through their verified roots.
Archive and pending states retain their native locators and any indexed filenames
without opening content. Linked datasets retain their external content-copy
references without fetching remote resources. Containers retain their kind; this
adapter does not invent a physical directory or flatten their components.
Archive execution, HDF virtual-content expansion and optional storage backends are
not certified by these read tests.

## Native messages

The message catalog verifies database/cluster identity and version `001` and reports
retained rows, null consumption markers and per-consumer positions. A null marker
alone is not interpreted as unfinished work: consumers and message types have
separate semantics that the handover assessment must verify.

Dataset creation prepares a message participant alongside the main native record.
The notification uses `messages_id_seq`, a retained process ID, the native
`openbis.common.dataSetCreated` type and Java polymorphic-list JSON encoding.
Allocation previews are sealed to the participant transaction; preparation
rechecks the exact inserted row. Actual coordinator tests prove one notification
on commit/replay and none on abort. Native creation timestamps use the database
default. Public mutation dispatch must include both participants.

## Evidence and reproduction

The observation manifest is
[`native-storage.json`](../fixtures/manifests/native-storage.json). Native SQL
observations, independent DSS/AFS API listings, and the original committed storage
inventory are retained. The four files in
[`native-files.json`](../fixtures/openbis-7.0.0/native-files.json) are copied from
that committed fixture and checked against its frozen sizes and SHA-256 digests.

```bash
source dev/environment.sh
uv run --frozen python tools/control_fixture.py \
  --reference-config "$PWD/dev/local/fixture.json" test \
  --manifest "$PWD/fixtures/manifests/foundation-fixture.json" \
  --suite native-files \
  --participant-env-file "$PWD/artifacts/fixtures/foundation participants ü/private/participants.env" \
  --native-env-file "$PWD/artifacts/fixtures/native mutation participants ü/private/native.env" \
  --storage-test-root "$PWD/artifacts/fixtures/new native-storage test ü" \
  --oracle-evidence "$PWD/artifacts/fixtures/openbis-7.0.0/evidence/observations/20261228T004025176489Z/seed-progress.json" \
  --validation-evidence "$PWD/fixtures/openbis-7.0.0/native-files.json"
```

The output root must be fresh. Tests use an isolated native database copy and copied
bytes; Java services never point at that copy. Temporary archive/pending statuses
test reference preservation and download rejection, not an actual archive job.
The separate `storage-catalog` and `native-organization` suites verify auxiliary
identities and transactional creation notifications. Real handover and exclusion
of every Java mutator remain T048. Production writes and full compatibility
certification remain disabled until their acceptance gates pass.
