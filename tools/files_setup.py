"""Bind file acceptance to an explicit isolated native copy and control database."""

import argparse
import hashlib
import json
from pathlib import Path
from types import SimpleNamespace

from compatibility_fixture import private
from compatibility_scenarios import load
from compatibility_setup import prepare
from native_fixture import digest, write_json


def catalog(settings, root):
    """Install original synthetic dataset metadata as an ordinary supplied release."""
    workspace = Path(__file__).resolve().parent.parent
    bundle_path = workspace / "fixtures/metadata/files.bundle.json"
    bundle = load(bundle_path)
    destination = root / "files-catalog"
    destination.mkdir()
    (destination / "files.json").write_bytes(bundle_path.read_bytes())
    repository = bundle["provenance"]["sourceUri"]
    policy = {"id": "files-maintainers", "repository": repository, "revision": "files-fixture-1"}
    write_json(
        destination / "manifest.json",
        {
            "format": "openmis.catalog/1",
            "revision": "files-fixture-1",
            "fixture_only": True,
            "authorities": [policy],
            "releases": [
                {
                    "provider": "File acceptance fixture",
                    "package_id": bundle["package"]["id"],
                    "generation": bundle["package"]["generation"],
                    "version": bundle["package"]["version"],
                    "source_repository": repository,
                    "source_revision": "sha256:"
                    + bundle["provenance"]["sourceArchiveDigest"]["value"],
                    "content_digest": digest(bundle_path),
                    "authority_ids": [policy["id"]],
                    "bundle_path": "files.json",
                }
            ],
        },
    )
    authority = json.loads(json.dumps(settings["authorities"][-1]))
    authority["policy"].update(policy)
    authority["policy"]["repository_id"] = (
        max(a["policy"]["repository_id"] for a in settings["authorities"]) + 1
    )
    return dict(
        settings,
        catalogs=settings["catalogs"] + [str(destination)],
        authorities=settings["authorities"] + [authority],
        repositories=dict(settings["repositories"], **{repository: "native_declarations"}),
    )


def run(args):
    root = args.output
    if not root.is_absolute() or root.exists() or root.is_symlink():
        raise ValueError("A fresh absolute file setup directory is required")
    root.mkdir(mode=0o700)
    workspace = Path(__file__).resolve().parent.parent
    previous = load(args.forms_settings)
    original = load(Path(previous["native_bindings"]))
    profile = load(Path(previous["profile"]))
    adapter = workspace / "crates/compatibility/src"
    inventory = {
        str(p.relative_to(adapter)): digest(p) for p in sorted(adapter.rglob("*")) if p.is_file()
    }
    inventory.update(
        {
            "workspace-manifest": digest(workspace / "Cargo.toml"),
            "dependency-lock": digest(workspace / "Cargo.lock"),
        }
    )
    profile.update(
        id="openbis-7.0.0-openmis-null-array-history-1-files-candidate",
        adapter_revision=hashlib.sha256(
            json.dumps(inventory, sort_keys=True, separators=(",", ":")).encode()
        ).hexdigest(),
        acceptance={},
    )
    selected = root / "candidate-profile.json"
    write_json(selected, profile)
    write_json(root / "adapter-files.json", inventory)
    bindings = root / "native"
    prepare(
        SimpleNamespace(
            fixture_config=args.fixture_config,
            control_manifest=args.control_manifest,
            output=bindings,
            worker=Path(previous["executable"]),
            fencing_probe=Path(original["cycles"]["fencing_probe"]),
            profile=selected,
            patch_manifest=Path(previous["patch_manifest"]),
            catalog_queries=Path(previous["catalog_queries"]),
            default_datastore=args.default_datastore,
            share=args.share,
        )
    )
    settings = dict(
        previous,
        format="openmis.files-scenarios/1",
        record_operations=True,
        native_bindings=str(bindings / "scenarios.json"),
        profile=str(selected),
        inspection=str(bindings / "inspection.json"),
        ui=str(args.ui),
        evidence_root=str(root / "evidence"),
        max_file_bytes=16 * 1024**3,
        transfer_lifetime_seconds=14400,
        afs_datastore=args.afs_datastore,
    )
    private(root / "settings.json", json.dumps(catalog(settings, root), indent=2) + "\n")
    print("Private native file settings prepared:", root / "settings.json")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ("forms-settings", "fixture-config", "control-manifest", "output", "ui"):
        parser.add_argument("--" + key, type=Path, required=True)
    for key in ("default-datastore", "afs-datastore", "share"):
        parser.add_argument("--" + key, required=True)
    run(parser.parse_args())


if __name__ == "__main__":
    main()
