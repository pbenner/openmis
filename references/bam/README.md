# Pinned BAM metadata source

OpenMIS prepares supplied BAM metadata in its product pipeline. Data stewards use
the resulting catalog; they do not run the exporter.

`sources.lock.json` pins v0.20.0 to commit
`97ed0e97f6d0a257fd1654fbe2f6bc1244e44b14`, the source archive, upstream dependency
lock, and license digests. The tools use the MIT license; the metadata definitions
use CC-BY-4.0. Both original notices are retained here.

Use an explicit absolute `BAM_SOURCE_ROOT` with no directory component named `tmp`.
The upstream traversal silently excludes such paths. OpenMIS diagnoses this before
launching it; no application-wide filesystem restriction or guessed replacement
directory is introduced.

```bash
git clone --depth 1 --branch v0.20.0 \
  https://github.com/BAMresearch/bam-masterdata.git "$BAM_SOURCE_ROOT"
git -C "$BAM_SOURCE_ROOT" rev-parse HEAD
uv sync --frozen --project "$BAM_SOURCE_ROOT" --no-dev
```

Verify the commit and `uv.lock` digest against the lock before execution. The
`bam_prepare.export.run_export` adapter accepts the source root, relative catalog
`bam_masterdata/datamodel/v0`, absolute upstream executable, and fresh, disjoint
export/scratch directories. It independently inventories source with AST parsing,
resolves imported ancestry without executing it, then runs the upstream exporter
and reconciles every definition and effective member. Class errors, omissions,
unknown fields, changed source, conflicting identities and unsupported source
structure fail preparation. Failed export logs remain available for diagnosis.

[The manifest](../../fixtures/manifests/bam-v0.json) records the verified
source/export inventory, normalization and local evidence paths. Native behavior,
dependency resolution and source review remain separate activation gates.

Install the preparation tool from this uv workspace or its built wheel. Supply a
JSON file containing the contract's `package` and `provenance` objects, and a
separate behavior binding file mapping each required script name to `kind`,
`source_digest` and `capability`. These are source claims, never review evidence.
All input locations are explicit absolute paths except the relative catalog path;
output and scratch directories must be fresh and disjoint from source and each other.

```bash
uv run --frozen --package openmis-bam-prepare openmis-bam-prepare \
  --source-root "$BAM_SOURCE_ROOT" \
  --catalog-path bam_masterdata/datamodel/v0 \
  --exporter "$BAM_SOURCE_ROOT/.venv/bin/bam_masterdata" \
  --metadata-file "$PREPARATION_METADATA" \
  --behavior-bindings "$BEHAVIOR_BINDINGS" \
  --output-root "$PREPARATION_OUTPUT" \
  --scratch-root "$PREPARATION_SCRATCH"
```

Successful output contains `masterdata.json`, `inventory.json`, `bundle.json` and
`preparation.json` with hashes and counts. Schema/format validation runs before
writing the bundle. Installed resources work independently of the checkout and
current directory. Rust consumers use `openmis_server::model_bundle::parse`, which
injects the shared contract validator into the pure domain parser. Both Rust
representations and the packaged Python schema are generated from the same
contract; `tools/generate_wire_types.py --check` detects drift.

Normalization preserves explicit translations, source positions and mappings,
C3 ancestry, overrides, unit spelling, multiplicity and JSON versus array values.
Pint 0.25.3 matches the upstream unit parser; it performs no value conversion.
Two pinned-source quirks have explicit representations: vocabulary annotations on
non-vocabulary properties are retained as optional `inactive.vocabulary_code`
source metadata, following upstream `_sync_property_type`; empty vocabulary term
labels remain empty. Displays may separately fall back to their codes.

Seven referenced institutional vocabularies (`BAM_FLOOR`, `BAM_HOUSE`,
`BAM_LOCATION`, `BAM_LOCATION_COMPLETE`, `BAM_OE`, `BAM_ROOM`, `PERSON_STATUS`)
are deliberately absent upstream: `openbis/get_entities.py` excludes them for
sensitivity, and `metadata/entities.py` bypasses internal validation of them.
Their references are preserved. No terms are invented; activation must resolve
them against authoritative definitions. A structurally valid bundle is not an
approved or semantically complete catalog.

The tracked `preparation-metadata.json` and `behavior-source-bindings.json` reproduce
the exact bundled artifact pinned by `dev/catalog/package.json`. Preparation uses
the recorded timestamp rather than generating a new one. `NOTICE` and
`CITATION.cff` were copied byte-for-byte from the digest-verified source archive.
The product packaging procedure in `docs/governance-development.md` preserves
these notices and keeps the separate synthetic provider explicitly fixture-only.
