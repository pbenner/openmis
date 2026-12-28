# Native metadata validation

T040 implements the measured openBIS 7.0.0/schema-213 subset. The pure domain
validator checks the complete proposed property map, assignment multiplicity,
required properties, protected definitions and value kinds. An update must merge
explicit changes into the locked current record before validation. Domain code has
no database, transport, configuration discovery or filesystem dependencies.

The versioned compatibility adapter loads the actual native definition and current
identity grants in the caller's transaction. It normalizes values, checks reference
visibility and exact target types, verifies vocabulary membership and checks native
assignment-level uniqueness. Missing, hidden, deleted and wrong-type reference
targets produce the same diagnostic. Unique errors never disclose the conflicting
record or its values. Current-record exclusion is an internal input from a locked
read, never a caller-provided identity.

`ValidatedProperties` is native-normalized data and a definition revision, not a
write authorization or commit permit. Mutation orchestration must acquire the
required resource, identity, definition and conflict locks, repeat checks at the
decision boundary and handle final native constraints. Public admission and native
mutation execution remain separate tasks; production writes remain disabled.

## Verified value rules

- Signed 64-bit integers retain precision beyond the binary64 integer range.
- Reals use native binary64 normalization, Java 21 decimal selection, signed zero,
  NaN and infinities. One thousand measured edge cases supplement the API probes.
- Dates and supported offset-aware timestamps are validated, with timestamps
  normalized to UTC. Fractional seconds cannot be silently discarded.
- JSON is checked without parsing it into floating-point values or reserializing
  the document. XML uses the pinned `roxmltree` parser with a node bound and no
  external entity resolver; DTD-dependent behavior remains unverified.
- Hyperlinks accept the measured HTTP, HTTPS and FTP protocols without contacting
  their targets. Protocol prefixes are reviewed constants, not deployment URLs.
- Native ordered arrays retain order and null members. Native multi-reference and
  vocabulary properties are sets; duplicate members are rejected.
- Explicit empty scalar values and empty arrays are rejected where native API
  normalization would erase empty-versus-unset intent. Reads continue to preserve
  existing native empty values. Empty string members of a nonempty string array
  remain representable.

Per-value, total-record, property-count and array-size bounds precede expensive
validation. Diagnostics omit property contents, scripts, SQL and credentials.

## Generated codes and unverified behavior

The inspected installation enables `create-continuous-sample-codes`. Its candidate
rule reads all native object codes, including deleted rows, finds the largest
numeric suffix for the type prefix, then increments it. Native API creation was
measured independently. Integer exhaustion fails explicitly. Only verified
alphanumeric prefixes are admitted; pattern-bearing prefixes and other generation
modes require additional evidence. The read-only candidate function does not
reserve a code or consume a sequence. T042 must serialize allocation with insertion
and persist the allocated identity in durable operation intent.

Native type groups and `inherit_properties` do not establish type ancestry.
Unverified ancestry, inherited-value behavior, scripts, transformations, property
schemas and assignment patterns block affected writes. Internal types are protected.
Reading or hashing native script source does not establish a verified equivalent.
The separately planned BAM behavior and approved catalog ancestry must supply their
own evidence before these gates can admit them. Array/JSON uniqueness has no
verified native equivalent and remains blocked when applicable.

## Reproducing evidence

The existing fixture must be the pinned isolated acceptance installation. All
inputs and fresh evidence outputs are explicit absolute paths. Examples below use
placeholders for operator-selected locations; no checkout working directory or
developer home is a runtime default.

```text
python3 tools/native_validation.py --reference-config <config> --java-home <jdk>
  --cases <cases.json> --source <NativeValidationOracle.java> --output <fresh-output>
python3 tools/native_validation_api.py --reference-config <config>
  --seed-profile <seed.json> --cases <validation-cases.json>
  --output <fresh-output> --fixture-only
python3 tools/native_code_probe.py --reference-config <config>
  --seed-profile <seed.json> --output <fresh-output> --fixture-only
python3 tools/control_fixture.py --reference-config <config> test
  --manifest <control-fixture-manifest> --suite behaviors
  --validation-evidence <native-api-observations.json>
```

The pure native oracle verifies the AS library digest against the release pack
inventory, then invokes its validator. Its evidence is normalization evidence only.
The API probe creates, reads and removes only its newly allocated temporary records,
saving identities before later steps. Successful cleanup preserves the existing
object inventory; native audit, session and allocation state advances. Failed
cleanup retains the exact identities for review and must not be reported as success.

`fixtures/manifests/native-real-validation.json` records native class and observation
digests for the frozen numerical corpus. `artifacts/acceptance/t040.json` records the
actual test runs and remaining exclusions. This evidence does not certify full
native writes, handover, history or storage interoperability.
