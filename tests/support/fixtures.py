"""Load evidence paths without treating configuration as compatibility certification."""

import json
import os
import re
from pathlib import Path
from typing import Any

# Artifact identity for the sole initial target; sourced from sources.lock.json.
REFERENCE_RELEASE_SHA256 = "7e213dfa00cff20d514acd0ce2b1c4b4a9cffe944372e598df00c6b4baedd80c"
FIXTURE_SEED = 7000
FIXED_TIMESTAMP = "2026-01-01T12:00:00+00:00"


class FixtureUnavailable(RuntimeError):
    """The explicitly requested native integration fixture cannot be exercised."""


def load_fixture(manifest_path: str | Path | None = None) -> dict[str, Any]:
    configured = (
        manifest_path if manifest_path is not None else os.environ.get("OPENMIS_FIXTURE_MANIFEST")
    )
    if not configured:
        raise FixtureUnavailable("Set OPENMIS_FIXTURE_MANIFEST to the verified T011 manifest")
    path = Path(configured)
    if not path.is_absolute():
        raise FixtureUnavailable("The reference manifest path must be absolute")
    try:
        manifest = json.loads(path.read_text())
    except (OSError, ValueError) as error:
        raise FixtureUnavailable(f"Cannot read reference manifest {path}: {error}") from error
    if not isinstance(manifest, dict) or manifest.get("release") != "7.0.0":
        raise FixtureUnavailable("The initial integration fixture must target openBIS 7.0.0")
    if manifest.get("release_bundle_sha256") != REFERENCE_RELEASE_SHA256:
        raise FixtureUnavailable(
            "Reference release bundle SHA-256 does not match the pinned 7.0.0 artifact"
        )
    commit = manifest.get("source_commit")
    if commit is not None and (
        not isinstance(commit, str) or re.fullmatch(r"[0-9a-f]{40}", commit) is None
    ):
        raise FixtureUnavailable(
            "Optional verified source commit must be a full lowercase commit ID"
        )
    for field in ("schema_manifest", "storage_manifest", "oracle_observations"):
        value = manifest.get(field)
        if not isinstance(value, str) or not value:
            raise FixtureUnavailable(f"Missing {field} evidence path in {path}")
        evidence = path.parent / value
        if not evidence.is_file():
            raise FixtureUnavailable(f"Missing {field} evidence file: {evidence}")
    return manifest
