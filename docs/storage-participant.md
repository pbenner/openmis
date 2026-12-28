# Durable storage participant

`coordination::storage_participant` owns filesystem staging, intent journals and
decision replay. It takes explicit immutable `StorageSettings`; it does not discover
paths from the working directory, environment, source checkout or openBIS defaults.
The versioned adapter supplies normalized paths relative to the selected native root.
The API does not expose arbitrary filesystem commands, roots or journal manipulation.

## Roots and supported profile

The native, staging and journal roots must already exist, be absolute and be disjoint.
Staging and journals are OpenMIS-owned private directories outside committed legacy
roots. Their filesystem/inode identities are registered in the control database; an
alias or replacement directory cannot silently assume an existing resource identity.
The worker composition root must validate its complete inventory for overlapping
roots across resources before assembling drivers. Individual driver construction
validates its own three roots; fencing additionally checks the full registered set.

This implementation requires Linux directory-descriptor operations, `openat2`, mount
identity inspection, nonblocking `flock`, durable directory/file synchronization and
atomic non-overwriting rename. Native and staging roots must share the same actual
mount, not merely a filesystem device. A broker can mount their configured common
ancestor once and use distinct child directories. The journal root may use another
persistent mount. Cross-mount effects, symbolic-link traversal, special files, file
hard links, special permission bits and extended attributes/ACLs are rejected. This
profile preserves ordinary POSIX owner, group and mode; it does not silently discard
unsupported metadata. A native integration requiring another layout needs an explicit
verified adapter/profile before admission.

All mutation paths are normalized, bounded root-relative components. Descriptor-based
opens cannot follow symlinks or escape a root; rename destinations must be absent.
Existing file replacements preserve their owner/group/mode. New file/directory modes
and the broker's owner/group are configured. The broker must run as the configured
owner with permission to apply the configured groups. No ownership escalation occurs
inside this library.

## Admission and preparation

File staging streams through a bounded buffer, computes a SHA-256 content digest and
synchronizes the payload. File size, concurrent blocking work and changes per operation
have explicit limits. Oversized or failed input streams remove their unexposed partial
payload. Large copies happen before native prepare locks. Staged content handles are
opaque; a caller cannot supply a path as a staged artifact.

Precondition inspection acquires ordered descriptor leases on affected paths and their
ancestors. These leases stay in the admission value until the control transaction has
persisted its claims. Sibling paths may proceed independently; a parent move/removal
conflicts with descendants. The same leases protect preparation and publication.
Cancellation of the async caller does not release a blocking task's budget or leases.

Migration 0008 records root identities, immutable intents, path reservations and permanent
artifact claims in the separate control database. The complete storage intent and path
claims are inserted in the operation-acceptance transaction. Batched SQL checks conflicts
and records the claims without one round trip per path. Capacity/conflict failure rolls
back acceptance. An artifact cannot be reused by another operation. The path claims
remain until coordinated publication; resolving a single storage participant does not
release the operation's barriers or declare success.

Preparation checks native before-images and staged identities, applies the intended
metadata, synchronizes payloads and writes an immutable journal plus prepared marker.
It leaves committed native paths untouched. Journal state contains root-relative paths,
object identities, content digests and the intended change; it is outside native roots.

## Decision replay and retention

Publication requires the persisted decision and current verified ownership. Every effect
rechecks ownership. Normal preparation requires the active enabled generation. After a
verified physical fence, resolution may use the new epoch while ordinary admission stays
blocked. A token check alone never substitutes for the process/descriptor exclusion
described in [writer-fencing.md](writer-fencing.md).

COMMIT moves an existing before-image to an owned backup, then publishes the staged
after-image with non-overwriting rename and directory synchronization. Moves and removals
similarly retain recognizable object identities. Replays recognize completed steps;
missing or contradictory objects remain integrity incidents. They never authorize an
overwrite, infer ABORT, rerun business mutations or reverse a COMMIT. Final verification
checks file digests and persisted metadata before recording participant resolution.

ABORT checks the unchanged native before-images and removes only artifacts bound to the
intent. Cleanup is idempotent, including interruption after removing some payloads.
COMMIT backups and immutable journals remain retained for subsequent coordinated version
publication/retention. Lock files are not unlinked while a generation may hold them.
Unbound abandoned uploads and directory staging need the later transfer quota/expiry
lifecycle; no public upload endpoint is enabled by this internal driver.

## Evidence and remaining integration

`cargo test -p openmis-coordination --test storage_participant` uses fresh control databases
and a selected absolute `OPENMIS_STORAGE_TEST_ROOT`. It requires the explicit control and
participant fixture credentials. Tests cover interruption/replay, partial abort cleanup,
preserved bytes, claims, unsafe paths/layouts, unsupported metadata, input failure,
capacity, stale ownership and cancellation while blocking I/O retains its leases.

These are real database/filesystem tests with controlled interruptions. They do not
certify power-loss behavior of every filesystem, actual process-crash orchestration,
native openBIS path interpretation or reader publication barriers. Those remain the
coordinator, adapter and acceptance tasks. No production mutation route is enabled.
