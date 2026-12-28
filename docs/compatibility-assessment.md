# Compatibility assessment

`crates/compatibility/src/assessment.rs` evaluates an inspected installation against
an operator-selected, immutable release profile. The public request selects a profile;
it must never supply its own artifact hashes, observations or passing test receipts.
Release manifests and collectors are trusted deployment inputs. An assessment is
read-only and is separate from authentication, authorization and ownership transfer.
A compatible report alone cannot activate writes.

Profiles default to the full qualification scope and require C01–C16 receipts.
An explicit `core_records` scope permits only `native.records` and requires all seven
`US1-C01`–`US1-C04`, `US1-C14`–`US1-C16` receipts. Reports retain this scope. These
receipts establish only the T054 story slice; they cannot qualify metadata-model
changes, file mutations, the later recovery matrix, clients, or the full product.
No scoped profile is published until its actual scenario evidence is complete.

The initial candidate is the checksum-pinned openBIS 7.0.0 release bundle, Java
21.0.13.1+2 and PostgreSQL 18.7. Its source inventory retains inspected resources and
coverage gaps. The release build's source commit remains null. An expected upstream
tag is not accepted as a verified build association. Missing source identity alone
does not reject an artifact-based candidate; contradictory verified associations do.

## Decisions

The evaluator checks bundle, installer, server and source-inventory digests; runtime
build and image identities; adapter and schema revisions; each database's explicit
name/cluster binding and migration revision; schema fingerprints; required native
services; registered datastore UUIDs and all inspected share/root bindings; and
required behavior discovered from native definitions. Unknown additional participants
or services are rejected. Omitting storage or a required database produces incomplete
evidence rather than a compatible report.

Issues identify a category, resource, reason and remediation without returning
credentials, script bodies, SQL errors or property contents. A mismatch produces
`incompatible`. Missing inspection or acceptance evidence produces `incomplete`.
Only a fully matching profile with all required current acceptance receipts can
produce `compatible` and expose its certified capabilities. Receipts bind the
adapter revision, release artifact and schema revision; changing the schema manifest
without updating its revision is invalid.

The checked-in profile has no production acceptance receipts. It therefore reports
`incomplete` and no certified capabilities. Positive-branch unit tests use explicitly
synthetic receipts in memory; they are never published as release evidence.

## Native inspection

`CatalogReader` takes a bounded read-only repeatable snapshot in each database. It
sets a local statement timeout, checks byte/row budgets before transferring catalog
payloads, and never allocates a sequence, runs a migration or executes a native script.
It inventories 19 categories: relations, columns, constraints, triggers, functions,
sequences, indexes, views, types, migration records, rewrite rules, namespaces,
extensions, routines, detailed type/column behavior, relation flags, index validity,
row-security policies and enum values. Migration source bytes are hashed unchanged.
View definitions come from the PostgreSQL catalog so reduced inspection privileges
do not replace them with null definitions.

Sequence positions, operational sequence owners and database-catalog names are not
schema shape. Their identities, effective privileges and fencing are checked by
their separate admission/ownership mechanisms. Only PostgreSQL-generated internal
foreign-key trigger numeric names are normalized, using the catalog's internal flag
and attached constraint identity. Trigger timing, target, action, enabled state and
definition remain compared. User-created lookalike names are not normalized.

The private `pg_dump`/reload fixture has 15 domain CHECK expressions with a different
cast representation. Inspection reports that difference and preserves it unchanged;
it does not attempt to prove arbitrary SQL expressions equivalent or silently rewrite
them. The original installation matches the frozen profile across all 19 categories.
A separately evidenced profile is needed to qualify a restored structural variant.

Native definition discovery identifies datatypes, assigned validator/managed-property
script digests, property schemas/transformations, assignment patterns, inherited
properties, generation-prefix constraints and unsupported multiplicities. Unknown
required behavior blocks compatibility. Script source is neither executed nor
included in diagnostics. Residual material records are identified and preserved;
extra legacy objects also fail the structural profile comparison.

Snapshots of separate databases and host files are not an atomic handover proof.
T048 must drain and fence outgoing writers and repeat the required identity/state
checks before ownership transfer. Operator evidence must cover Java mutators,
external writers, restart policy, journals, queues and storage permissions.

## Evidence

[`native-assessment.json`](../fixtures/manifests/native-assessment.json) records the
fixture collector, explicit inputs, shared catalog queries, source/dependency
fingerprints, runtime probe and generated candidate manifests. The collector checks
existing frozen schema and committed-byte observations, verifies installed service
artifacts against the release pack, and never logs in through the native API.
Native catalog tests preserve sequence positions and prepared-work state and cover
budget exhaustion, wrong identity bindings and required-rule discovery. Temporary
definition changes in the isolated copied database are rolled back.

```bash
source dev/environment.sh
cargo test -p openmis-compatibility --test assessment
uv run --frozen python tools/control_fixture.py \
  --reference-config "$PWD/dev/local/fixture.json" test \
  --manifest "$PWD/fixtures/manifests/foundation-fixture.json" \
  --suite assessment-catalog \
  --native-env-file "$PWD/artifacts/fixtures/native mutation participants ü/private/native.env"
```

The fixture collector accepts explicit paths through
`tools/native_assessment_profile.py --help` and requires a fresh output directory.
Its candidate profiles are test evidence, not an automatic production qualification
service. Public report persistence/dispatch and verified handover are later tasks.
