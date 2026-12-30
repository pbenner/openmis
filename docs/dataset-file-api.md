# Existing dataset files

The file API uses the verified native storage reader and explicit committed-root
capabilities. It requires current native dataset permission and honors publication
barriers. Neither a file ID nor a saved cursor grants access.

`GET /api/v1/datasets/{dataset_id}/files` returns a typed page with a strong ETag.
Opaque cursors bind the principal, dataset, page size and current native inventory.
They work across replicas. Changed inventories produce a stale-cursor error.
Entries preserve exact logical filenames, directory flags and known sizes. An
unavailable native size is null. Native CRC bits and opaque checksum text remain
metadata; they are never presented as a verified SHA-256.

The page's storage view reports available, unavailable, archived, external or
container state, including datasets with no enumerable entries. An absent path-info
index does not establish an empty dataset. Available filesystem inventories must
match an existing index. Missing bytes or mismatched identities fail explicitly.
Private AFS `.afs` components remain hidden; native snapshots and trash retain their
ordinary visibility. Configured physical roots and native physical locators are
excluded from public metadata. External references are retained without being fetched.

Stable file IDs are derived from the exact dataset and logical path. Migration
`0018_file_references.sql` retains immutable mappings in the separate control store,
so Unicode names and paths longer than the public ID limit work across replicas.
The mapping contains no configured root or credential. Downloads resolve it only
after current dataset authorization, then repeat native authorization and publication
checks while pinning content. A native schema is never changed for these mappings.

`GET /api/v1/datasets/{dataset_id}/files/{file_id}/content` streams one pinned regular
file. It supports a single closed, open-ended or suffix byte range. Partial results
use 206 and exact `Content-Range`/`Content-Length`; unsatisfiable ranges use 416.
An exact strong `If-Range` ETag permits a partial response. A different or unsupported
validator returns the full current file. Malformed or repeated range headers fail.
Directory and unavailable-content requests never return successful file bodies.

The strong content ETag and `X-Content-SHA256` identify the inspected whole file,
including for a ranged response. A logical replacement does not change an already
pinned download. Unexpected in-place changes fail the stream. The server assembles at most 1 MiB per HTTP frame using positional reads of at most
64 KiB. It checks session validity, native permissions and publication state before
and after assembling each frame. A failed second check discards the buffered frame.
Revocation, expired credentials, unavailable metadata or a changed inode abort the response. The declared
content length lets clients distinguish truncation from successful completion.

Stream slots and descriptor budgets remain held until completion or body drop. Chunk
sizes, file sizes and lifetime/deadline limits are bounded. The HTTP request deadline
covers initial admission and pinning; the pinned-file lifetime and chunk deadline
cover the response body. Storage identity is checked for each positional read, and
HTTP backpressure bounds assembly to one frame and one scratch read. The frame limit
is an implementation memory/authorization boundary, independent of upload chunk sizes;
it does not require clients to read the response in matching chunks. Complete memory
and throughput qualification remains subject to the later performance acceptance tasks.

Trusted assembly constructs `StorageReader<Publication, NativeCommittedFiles>` with
explicit bindings and attaches `DatasetFileServices`. The default executable advertises
these operations only when that service is attached; it never guesses a storage root.
The local operator must register the committed-root identity before constructing the
read capability. No staging, state or writable filesystem capability reaches HTTP.

The actual HTTP suite uses copied committed DSS/AFS fixture bytes and the original
read-only native metadata. Additional copied-tree files exercise long names, empty
files and multi-chunk failure. It checks replica pagination, ranges, byte hashes,
stream capacity, logical replacement, in-place changes, revoked sessions and unavailable
external/container content. It does not certify native file mutation or archive jobs.
