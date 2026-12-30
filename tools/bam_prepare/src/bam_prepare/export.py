"""Bound the trusted upstream exporter and reconcile every source definition/member."""

from __future__ import annotations

import json
import subprocess
from pathlib import Path
from typing import Any

from .inventory import inventory_source

COMMON_FIELDS = {
    "code",
    "description",
    "description_de",
    "prev_versions",
    "iri",
    "id",
    "row_location",
}
TYPE_FIELDS = COMMON_FIELDS | {
    "validation_script",
    "generated_code_prefix",
    "auto_generate_codes",
    "main_dataset_pattern",
    "main_dataset_path",
    "url_template",
}
MEMBER_FIELDS = COMMON_FIELDS | {
    "property_label",
    "property_label_de",
    "units",
    "data_type",
    "vocabulary_code",
    "object_code",
    "multivalued",
    "metadata",
    "dynamic_script",
    "ordinal",
    "mandatory",
    "show_in_edit_views",
    "section",
    "unique",
    "internal_assignment",
    "label",
    "label_de",
    "official",
    "url_template",
}
# Defaults inspected in the pinned metadata definitions. A runtime value must
# not introduce semantics absent from both source and these upstream defaults.
DEFAULTS: dict[str, Any] = {
    "description_de": None,
    "prev_versions": None,
    "iri": None,
    "validation_script": None,
    "main_dataset_pattern": None,
    "main_dataset_path": None,
    "url_template": None,
    "property_label_de": None,
    "units": None,
    "vocabulary_code": None,
    "object_code": None,
    "multivalued": False,
    "metadata": None,
    "dynamic_script": None,
    "ordinal": None,
    "show_in_edit_views": True,
    "unique": None,
    "internal_assignment": None,
    "label_de": None,
    "official": True,
    "auto_generate_codes": True,
}


def validate_export_paths(source: Path, output: Path, scratch: Path) -> None:
    paths = (source, output, scratch)
    if any(not p.is_absolute() for p in paths):
        raise ValueError("Explicit absolute source, export and scratch roots are required")
    if "tmp" in source.parts or "tmp" in source.resolve().parts:
        raise ValueError(
            "The pinned BAM exporter skips a source path with a 'tmp' directory component; "
            "select an explicit source root outside that component before exporting"
        )
    resolved = [p.resolve() for p in paths]
    if any(
        a.is_relative_to(b) or b.is_relative_to(a)
        for i, a in enumerate(resolved)
        for b in resolved[i + 1 :]
    ):
        raise ValueError("Source, export and scratch roots must not overlap")


def _check_fields(source: dict[str, Any], runtime: dict[str, Any], allowed: set[str]) -> None:
    unknown = (runtime.keys() | source.keys()) - allowed
    if unknown:
        raise ValueError(f"Unrecognized required export semantics: {sorted(unknown)}")
    for field, default in DEFAULTS.items():
        if field in runtime and field not in source and runtime[field] != default:
            raise ValueError(f"Source/default export mismatch for {source['code']}.{field}")
    if "generated_code_prefix" in runtime and "generated_code_prefix" not in source:
        if runtime["generated_code_prefix"] != source["code"][:3]:
            raise ValueError(f"Source/default generated prefix mismatch: {source['code']}")
    for field, declared in source.items():
        if field in {"id", "row_location"}:
            # Upstream computes source locations and identifiers separately.
            continue
        expected = declared
        if field in {"description", "description_de"} and isinstance(expected, str):
            expected = expected.strip()
        if field == "property_label" and source.get("units") and isinstance(expected, str):
            # The pinned apply_units_to_property_label validator appends exactly
            # this suffix. Existing bracketed labels are retained by upstream.
            if "[" not in expected and "]" not in expected:
                expected += f" in [{source['units']}]"
        if field not in runtime or runtime[field] != expected:
            raise ValueError(f"Source/export mismatch for {source['code']}.{field}")


def reconcile_export(
    inventory: dict[str, Any], exported: dict[str, Any], *, diagnostics: str
) -> dict[str, Any]:
    if (
        "Failed to process class" in diagnostics
        or "Traceback (most recent call last)" in diagnostics
    ):
        raise ValueError("The upstream export reported a class failure: Failed to process class")
    indexed = {}
    for source in inventory["definitions"]:
        key = (Path(source["source"]["path"]).stem, source["code"])
        if key in indexed:
            raise ValueError("Source module basenames collide in the upstream export namespace")
        indexed[key] = source
    observed = {}
    for module, group in exported.items():
        if not isinstance(group, dict):
            raise ValueError("Invalid upstream module export")
        for code, entity in group.items():
            if not isinstance(entity, dict) or not isinstance(entity.get("defs"), dict):
                raise ValueError("Invalid upstream entity export")
            key = (module, code)
            if key not in indexed:
                raise ValueError(f"Unexpected uninventoried exported definition: {module}/{code}")
            if entity["defs"].get("code") != code:
                raise ValueError("Exported entity key and native code disagree")
            source = indexed[key]
            member_key = "terms" if source["kind"] == "vocabulary" else "properties"
            if set(entity) - {"defs", "code", member_key}:
                raise ValueError("Unrecognized required entity export semantics")
            _check_fields(source["fields"], entity["defs"], TYPE_FIELDS)
            members = entity.get(member_key)
            if not isinstance(members, list):
                raise ValueError(f"Missing exported {member_key}: {code}")
            expected = {m["fields"]["code"]: m for m in source["effective_members"]}
            actual = {}
            for member in members:
                if not isinstance(member, dict) or not isinstance(member.get("code"), str):
                    raise ValueError(f"Invalid exported {member_key} member: {code}")
                if member["code"] in actual:
                    raise ValueError(f"Duplicate exported {member_key} member: {code}")
                actual[member["code"]] = member
            if actual.keys() != expected.keys():
                raise ValueError(f"Missing or unexpected exported {member_key} member: {code}")
            for member_code, member in actual.items():
                _check_fields(expected[member_code]["fields"], member, MEMBER_FIELDS)
            observed[key] = {
                "source": source,
                "runtime": entity,
                "members": [{"source": expected[m["code"]], "runtime": m} for m in members],
            }
    missing = indexed.keys() - observed.keys()
    if missing:
        raise ValueError(f"Missing source definitions from export inventory: {sorted(missing)}")
    records = [observed[key] for key in sorted(observed)]
    return {
        "definitions": records,
        "source_counts": inventory["counts"],
        "runtime_counts": {
            "entityTypes": sum(r["source"]["kind"] != "vocabulary" for r in records),
            "vocabularies": sum(r["source"]["kind"] == "vocabulary" for r in records),
            "effectivePropertyAssignments": sum(
                len(r["members"]) for r in records if r["source"]["kind"] != "vocabulary"
            ),
            "vocabularyTerms": sum(
                len(r["members"]) for r in records if r["source"]["kind"] == "vocabulary"
            ),
        },
        "skipped_definitions": [],
    }


def run_export(
    source_root: Path,
    catalog_path: Path,
    *,
    executable: Path,
    output_root: Path,
    scratch_root: Path,
    timeout_seconds: int = 300,
) -> tuple[dict[str, Any], dict[str, Any]]:
    catalog = source_root / catalog_path
    validate_export_paths(source_root, output_root, scratch_root)
    validate_export_paths(catalog, output_root, scratch_root)
    if not executable.is_absolute() or not executable.is_file() or timeout_seconds <= 0:
        raise ValueError("An explicit upstream executable and positive timeout are required")
    before = inventory_source(source_root, catalog_path)
    if output_root.exists() or scratch_root.exists():
        raise ValueError("Export and scratch directories must be fresh")
    output_root.mkdir(parents=True, mode=0o700)
    scratch_root.mkdir(parents=True, mode=0o700)
    log_path = scratch_root / "upstream-export.log"
    with log_path.open("wb") as log:
        result = subprocess.run(
            [
                str(executable),
                "export_to_json",
                "--python-path",
                str(catalog),
                "--export-dir",
                str(output_root),
                "--single-json",
                "true",
            ],
            cwd=scratch_root,
            stdin=subprocess.DEVNULL,
            stdout=log,
            stderr=subprocess.STDOUT,
            timeout=timeout_seconds,
            check=False,
        )
    if log_path.stat().st_size > 1_048_576:
        raise ValueError("Upstream export diagnostics exceed their byte budget")
    diagnostics = log_path.read_text()
    if result.returncode:
        raise ValueError(
            f"Upstream export failed with exit status {result.returncode}; inspect {log_path}"
        )
    path = output_root / "masterdata.json"
    if not path.is_file() or path.is_symlink() or path.stat().st_size > 67_108_864:
        raise ValueError("Missing or oversized upstream masterdata.json")
    exported = json.loads(path.read_text())
    if not isinstance(exported, dict):
        raise ValueError("The upstream export must be an object")
    after = inventory_source(source_root, catalog_path)
    if before != after:
        raise ValueError("Source definitions changed during upstream export")
    return before, reconcile_export(before, exported, diagnostics=diagnostics)
