# Native lifecycle profile

OpenMIS maps lifecycle actions to the pinned openBIS 7.0.0 schema-213 behavior.
The independent Java probe and its archived source are recorded in
[`native-lifecycle.json`](../fixtures/manifests/native-lifecycle.json). Its 38
outcomes include nine rejections. Temporary probe records were removed; existing
research records, relations, and uploaded physical bytes were preserved.

`LifecycleWriter` validates a command inside the coordinator's native transaction.
It checks the current actor, native scopes, canonical revision, definitions,
dependencies, and frozen/protected state before producing a plan. The coordinator
persists that plan and any chosen deletion ID before `apply_in` consumes a native
sequence or changes rows. A transaction seal rejects another connection, repeated
application, and rollback to a savepoint preceding validation. `recheck_in` verifies
identity expiry, permissions, definitions, and the resulting native state before
prepare. These adapters do not commit transactions or grant ownership themselves.

## Deletion and restoration

| Target | Verified behavior |
| --- | --- |
| Empty space/project | Permanent native deletion; native foreign keys remove scoped grants and preserve the release's history-reference behavior. Nonempty targets are rejected. |
| Collection | Trash its native samples and datasets, subject to component ownership and protected-state checks. |
| Object | Trash direct components and owned datasets; semantic references do not cascade. Nested sample containers are rejected before writing: the native probe rejects that case at commit. |
| Dataset | Trash the verified component closure only when its ancestor-container and owner conditions permit it. Provenance descendants are not automatically deleted. |
| Restoration | Restore the whole recorded deletion batch, clear its deletion markers, and remove the batch record. Preserve earlier independent batches. An owner still in another trash batch must be restored first. |

Only explicit deletion roots receive `orig_del`; implicit members receive `del_id`
without a new `orig_del`. Existing property rows, metadata, versions, registration
attribution, and storage references remain intact. Native relationships and
metaproject assignments receive the batch marker. Restoration uses the native
relationship consistency triggers, so an edge remains hidden if its other endpoint
still belongs to another deletion batch. Modification time/actor follow native
rules; restoration refreshes neighbors of the original deletion roots, rather than
all implicitly restored members.

Null deletion reasons are invalid. Empty reasons are valid; text is limited to the
native 2,000-character field, including Unicode characters.

An existing property reference to a trashed object may survive an unrelated edit.
Explicitly supplying that reference again is rejected. The validation request
carries explicit property keys and checks equality with locked prior values;
omitted prior state or an absent key set cannot bypass reference admission.

## Dataset actions and boundaries

Physical dataset trash/restore preserves `external_data` and file locations.
Linked dataset trash/restore preserves `link_data` and content-copy references;
no external content is fetched. AVAILABLE, LOCKED and ARCHIVED are the bundled
enum's deletable states. ARCHIVE_PENDING, UNARCHIVE_PENDING and BACKUP_PENDING
are rejected for deletion; unknown states are unsupported.

Container archive/unarchive requests are native no-ops. This fixture has no
configured physical archiver: native physical archive/unarchive requests fail,
and OpenMIS reports them as unsupported instead of manufacturing a status change.
Linked archive actions, AFS-dependent cascades, projects with attachments, nested
sample-container cascades and unknown required scripts/behaviors remain outside
this lifecycle profile. T046 supplies the subsequent storage integration; positive
archiver behavior requires its own independent evidence.

Restore requires current access to the complete batch and the native deletion
registrator/administrator rule. Scoped users may delete their own empty space even
though that operation removes their grant: exclusive access locks and an exact
post-deletion grant check distinguish the intended revocation from another access
change. Identity expiry still aborts the operation.

## Publication and bounds

All affected records and research query domains participate in publication.
Permanent deletion also publishes native access changes. Missing and hidden record
IDs use the same class-wide negative-read boundary; neither an unpublished deletion
nor a target-specific lock is revealed as a premature or distinguishable 404.
Unknown or ineligible principals are denied before publication admission.

Discovery follows the affected neighborhood, with limits of 4,096 records and
65,536 relation rows. Native JSON size is checked before row/property/edge transfer,
with an 8 MiB per-selection limit and a 16 MiB combined fingerprint limit. The
initial verified implementation retains nonblocking table locks against cascade
phantoms through the coordinator decision. This serializes overlapping native
writes and is a documented concurrency limit, not a scalability certification.

Native history appending is T045; HTTP lifecycle routes are T049. Production write
admission and full compatibility certification remain disabled until their gates
pass.

## Reproduction

Use the isolated restored native database, never the running Java baseline, for
mutation tests. All fixture locations are explicit arguments and support spaces
and Unicode.

```bash
source dev/environment.sh
cargo test --locked -p openmis-compatibility --test lifecycle-rules --test lifecycle-graph
uv run --frozen python tools/control_fixture.py \
  --reference-config "$PWD/dev/local/fixture.json" test \
  --manifest "$PWD/fixtures/manifests/foundation-fixture.json" \
  --suite lifecycle-storage \
  --native-env-file "$PWD/artifacts/fixtures/native mutation participants ü/private/native.env"
```

`lifecycle-values` verifies retained versus explicitly supplied trash references.
The `native-organization` suite additionally needs the fixture's participant
environment and runs actual prepare/decision/publication lifecycle roundtrips,
including replay, expiry rollback, separate trash batches and permanent deletion.
