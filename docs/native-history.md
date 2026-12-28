# Native history

The pinned openBIS 7.0.0 database maintains history through 53 PostgreSQL rewrite
rules. OpenMIS executes native record/property/relationship changes inside the
coordinator participant transaction; those rules append or close history intervals
in that same transaction. It does not insert duplicate audit entries into the native
history tables. Before mutation validation and preparation, the adapter checks the
rules' names, relations, enabled state and exact definitions against the measured
release profile. Missing, disabled, additional or changed history rules reject
writes. This check supplements the complete installation assessment in T047.

The independent native probe and archived source are recorded in
[`native-history.json`](../fixtures/manifests/native-history.json). Its 23 snapshots
cover initial values, edits, no-op edits, arrays and reference memberships, exact
JSON text changes, clearing/reintroducing values, a second actor, and trash/restore.
Probe records were removed and existing records preserved. The unchanged native
rules are also extracted in `fixtures/openbis-7.0.0/native-history-rules.sql`.

## Representation

History is a set of validity intervals, not a reconstruction of command events.
`HistoryReader` includes closed property intervals and the current native property
rows, relationship intervals (including current relationships), and dataset content
copy history. Spaces have no native history rows. Metadata/description edits and
trash operations do not acquire invented history entries when the native rules do
not create them. Successful coordinator operation records remain a separate source
of operational outcomes.

Each entry preserves its source table and technical key, entity identity, nullable
native author, microsecond validity bounds, property datatype, exact scalar/JSON
text, array order/nulls, vocabulary labels, reference identities, relationship
kind/ordinal/annotations, or content-copy/storage-management references. Current
property entries are explicitly identified as current projections. Their stable
row key is not an immutable event ID: changing the property produces a new closed
interval and updates that projection.

Native attribution is retained literally. Updating an existing property row does
not replace its original property author with the editing actor. The record's
modifier is updated separately, according to native mutation rules. An absent
historical author remains absent, never the reader or a guessed system identity.
The public DTO mapping in T049 must retain this distinction and nullable authors.

## Access, publication and limits

Every read checks the current principal and root access, enters publication permits,
then repeats its selection in a read-only repeatable snapshot before returning.
Existing referenced records are checked against current permissions; inaccessible
references and relationship annotations are redacted. Historical identities of
removed records remain attached to the authorized root history. Missing and hidden
roots share the same query-domain publication boundary. Ineligible principals are
rejected before that boundary.

Cursors bind the principal, root, source/key order, normalized history content and
publication revision. A history or permission change invalidates the cursor.
Timezone changes do not change entry times, values or revisions. Row and byte
budgets are checked before transferring payloads. Histories beyond the configured
scan budget return capacity errors rather than incomplete pages. The initial
adapter reserves all native query domains to cover historical reference visibility;
this is a conservative concurrency limit, not a performance certification.

Read tests compare property intervals with independent native API observations,
exercise every owner mapping, pagination, missing/hidden roots, publication failures,
row/byte budgets and timezone independence. Actual coordinator tests verify one
append for a changed property, preservation of earlier entries, no duplicate append
on replay/equal edits, unavailable reads before publication, and complete rollback
of history on expired identity or changed-definition rejection.

History routes and UI are T049/T113. Production writes and full compatibility
certification remain disabled until their acceptance gates pass.

## Reproduction

```bash
source dev/environment.sh
uv run --frozen python tools/control_fixture.py \
  --reference-config "$PWD/dev/local/fixture.json" test \
  --manifest "$PWD/fixtures/manifests/foundation-fixture.json" \
  --suite history \
  --oracle-evidence "$PWD/artifacts/fixtures/openbis-7.0.0/evidence/observations/20261228T004025176489Z/seed-progress.json"
```

The `native-organization` suite separately uses the participant and copied-native
environment files and verifies actual prepare/decision/publication behavior. Never
run those direct mutation tests against the live Java fixture database.
