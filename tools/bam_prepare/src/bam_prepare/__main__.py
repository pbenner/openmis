"""Prepare an unapproved declarative bundle from explicitly located BAM sources."""

from __future__ import annotations

import argparse
import hashlib
import json
import subprocess
from pathlib import Path
from typing import Any

from .export import run_export
from .normalize import prepare_bundle


def load_object(path: Path) -> dict[str, Any]:
    if not path.is_absolute() or path.is_symlink() or not path.is_file():
        raise ValueError(f"Expected an absolute regular JSON file: {path}")
    if path.stat().st_size > 67_108_864:
        raise ValueError(f"JSON input exceeds 64 MiB: {path}")

    def unique(pairs: list[tuple[str, Any]]) -> dict[str, Any]:
        result: dict[str, Any] = {}
        for key, value in pairs:
            if key in result:
                raise ValueError("Duplicate JSON object key")
            result[key] = value
        return result

    def constant(_: str) -> None:
        raise ValueError("Nonfinite JSON number")

    value = json.loads(
        path.read_text(encoding="utf-8"), object_pairs_hook=unique, parse_constant=constant
    )
    if not isinstance(value, dict):
        raise ValueError("Expected a JSON object")
    return value


def save(path: Path, value: dict[str, Any]) -> str:
    data = (json.dumps(value, ensure_ascii=False, indent=2, allow_nan=False) + "\n").encode()
    # All results live in the fresh output root owned by this invocation.
    with path.open("xb") as stream:
        stream.write(data)
    return hashlib.sha256(data).hexdigest()


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source-root", type=Path, required=True)
    parser.add_argument("--catalog-path", type=Path, required=True)
    parser.add_argument(
        "--exporter",
        type=Path,
        required=True,
        help="Absolute upstream bam_masterdata executable in its locked environment",
    )
    parser.add_argument("--output-root", type=Path, required=True)
    parser.add_argument("--scratch-root", type=Path, required=True)
    parser.add_argument(
        "--metadata-file",
        type=Path,
        required=True,
        help="JSON object containing package and provenance",
    )
    parser.add_argument(
        "--behavior-bindings",
        type=Path,
        help="Declared source digests and required capabilities; not approvals",
    )
    parser.add_argument("--timeout-seconds", type=int, default=300)
    args = parser.parse_args(argv)
    try:
        metadata = load_object(args.metadata_file)
        if set(metadata) != {"package", "provenance"} or any(
            not isinstance(metadata[key], dict) for key in metadata
        ):
            raise ValueError(
                "Preparation metadata must contain only package and provenance objects"
            )
        if metadata["provenance"].get("catalogPath") != args.catalog_path.as_posix():
            raise ValueError("Provenance catalogPath must match the explicitly selected catalog")
        bindings = load_object(args.behavior_bindings) if args.behavior_bindings else {}
        inventory, reconciled = run_export(
            args.source_root,
            args.catalog_path,
            executable=args.exporter,
            output_root=args.output_root,
            scratch_root=args.scratch_root,
            timeout_seconds=args.timeout_seconds,
        )
        exported = load_object(args.output_root / "masterdata.json")
        bundle = prepare_bundle(
            inventory,
            exported,
            package=metadata["package"],
            provenance=metadata["provenance"],
            behavior_registry=bindings,
        )
        inventory_digest = save(args.output_root / "inventory.json", inventory)
        bundle_digest = save(args.output_root / "bundle.json", bundle)
        receipt = {
            "format": "openmis.bam-preparation/1",
            "bundle_sha256": bundle_digest,
            "inventory_sha256": inventory_digest,
            "source_counts": reconciled["source_counts"],
            "runtime_counts": reconciled["runtime_counts"],
            "normalized_counts": bundle["inventory"]["normalizedCounts"],
            "activation_approved": False,
            "native_behavior_verified": False,
        }
        save(args.output_root / "preparation.json", receipt)
    except (ValueError, OSError, subprocess.SubprocessError) as error:
        parser.exit(1, f"Preparation failed: {error}\n")
    print(
        f"Prepared {args.output_root / 'bundle.json'}; activation requires separate verification."
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
