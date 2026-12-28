# Native record API

T049 transport and native worker services are implemented. The default executable
registers canonical read services and keeps mutation dispatch disabled pending
the story-level compatibility and deployment gate (T054). This document describes the implemented transport and receipt
boundaries; it is not a US1 or full-compatibility certificate.

Authenticated entity, relation and history reads use the pinned native adapters
and the control-store publication barrier. Entity IDs and property values retain
native meaning. Integers and real values use their lossless string formats; JSON
properties remain JSON text. A null array element is distinct from an absent
property and from JSON text containing `null`.

Native records can lack an author or timestamp. Attribution preserves each as
`null`. History entries describe native validity intervals in `native_metadata`;
their `action` identifies the interval kind. An interval is not converted into an
invented before/after event. Dataset placement can name an object, and the native
metadata retains both object and collection ownership where both exist. Native
storage descriptors do not expose service-private physical roots.

Read responses have `Cache-Control: no-store` and a strong ETag. Default entity
browsing follows native keyset order, with limits from 1 to 200. Cursors are opaque,
expire after 15 minutes, and bind the principal, route arguments and page limit.
They work across API replicas. A changed publication view produces
`409 stale_cursor`; restart pagination. Unsupported filtering/sorting options
produce an explicit error until their query services are implemented.

Mutation routes require an idempotency key. Updates, deletion, restoration,
lifecycle changes and relation deletion also require a single strong `If-Match`.
Omitted, null and explicitly supplied fields remain distinct in durable request
identity. A different payload or precondition under the same key is a conflict.
Native validation and locked precondition checks belong to the worker.

When dispatch is registered, a submitted request returns a typed `202 Operation`
and a polling `Location`. `queued` means durable dispatch before native admission;
it promises neither successful validation nor a native change. Its revision is
`q:<revision>`. The tracking ID remains the same after native admission, and the
original request time is retained. A rejected request becomes failed or cancelled
without an invented native operation. Current target visibility is checked for
initial responses, polling, listing, cancellation and replays.

Queued cancellation is serialized with native admission using the original
request identity lock. A successful cancellation prevents further admission,
retains the retry identity and authorization scope, and prunes the private request
body. Its separate cancellation receipt confirms this control-store action.
Once native admission has happened, the existing decision-aware cancellation
protocol applies. Neither path can reverse a durable commit decision.

Control schema migrations 14–16 add shared read cursors, retained queued
receipt scope and immutable native receipt authorization evidence. They run through explicit control-store migration, never against a
legacy database and never as an implicit server-startup action.

## Native worker

`services::native::NativeDispatcher` decodes stored contract requests using current
native type definitions, then calls the release-pinned writers within the existing
coordinator. Main and message participant identities, the dataset store and native
settings are injected by trusted assembly. A request cannot choose a database,
credential, storage root or deployment path. Dataset creation includes its native
message notification in the same durable decision.

The native worker preserves the queued tracking ID. Creation, updates, restore and
lifecycle return an `entity` result; relation creation returns `relation`; deletion
returns `deletion` with the native purge/trash distinction. Result construction
reads the retained native transaction through a private publication forecast. In
the normal generation, its ETag equals the subsequent published entity/relation
read. Public readers continue to block on unsettled publication. Recovery verifies
committed contents and follows the original decision without replaying business
SQL. Replays retain the original result and revision; a recovery epoch or a later
change can make that historical revision stale.

Retained receipt scopes are immutable, bounded control-store evidence, not an
access grant. Status checks require fresh native permissions for every retained
scope and reject foreign access/definition publication barriers. They can inspect
pending status while the operation owns a barrier; this Boolean-only path cannot
return unpublished record data. Completed entity/relation results additionally
require current target visibility. Purged spaces/projects use their retained authorization scope, so their
disappearance does not itself hide the delete receipt. Trashed research records
still require current target visibility; removed relations additionally recheck
their retained endpoints. Permission revocation still denies access.

Validation rejects unsupported fields explicitly. Current verified adapters do
not rename codes, relocate a restore batch, or archive physical storage. Research
metadata accepts the native string-to-string map encoded as JSON text. Dataset
creation currently exposes the verified container-dataset path with an explicitly
configured datastore. These boundaries must be reflected in the final compatibility
profile; they are not evidence of full native application roundtrips (T054).

Component integration can be run with the fixture runner's `native-dispatch`
suite and explicit participant/native environment files. It exercises all five
record kinds, relation creation/deletion, message participation, lifecycle,
conditional rejection, replay, pending status visibility and deletion receipts
against disposable copies of the native databases.
