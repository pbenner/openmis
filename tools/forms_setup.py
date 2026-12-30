"""Prepare private guided-form bindings from an existing isolated native fixture."""

import argparse
import hashlib
import json
from pathlib import Path
from types import SimpleNamespace

from compatibility_fixture import private
from compatibility_scenarios import load
from compatibility_setup import prepare
from native_fixture import digest, write_json


def run(args):
    root = args.output
    if not root.is_absolute() or root.exists() or root.is_symlink():
        raise ValueError("A fresh absolute form setup directory is required")
    root.mkdir(mode=0o700)
    workspace = Path(__file__).resolve().parent.parent
    previous = load(args.governance_settings)
    original = load(Path(previous["native_bindings"]))
    read_settings = load(Path(original["read_worker_settings"]))
    shares = {store["share"] for store in read_settings["storage"]["stores"]}
    if len(shares) != 1:
        raise ValueError("An unambiguous existing native share binding is required")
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
        id="openbis-7.0.0-openmis-null-array-history-1-forms-candidate",
        adapter_revision=hashlib.sha256(
            json.dumps(inventory, sort_keys=True, separators=(",", ":")).encode()
        ).hexdigest(),
        acceptance={},
    )
    selected = root / "candidate-profile.json"
    write_json(selected, profile)
    write_json(root / "adapter-files.json", inventory)
    catalog = root / "catalog"
    catalog.mkdir()
    bundle_path = workspace / "fixtures/metadata/forms.bundle.json"
    bundle = json.loads(bundle_path.read_text())
    (catalog / "forms.json").write_bytes(bundle_path.read_bytes())
    repository = bundle["provenance"]["sourceUri"]
    policy = {"id": "forms-maintainers", "repository": repository, "revision": "forms-fixture-1"}
    write_json(
        catalog / "manifest.json",
        {
            "format": "openmis.catalog/1",
            "revision": "forms-fixture-1",
            "fixture_only": True,
            "authorities": [policy],
            "releases": [
                {
                    "provider": "Guided forms acceptance fixture",
                    "package_id": bundle["package"]["id"],
                    "generation": bundle["package"]["generation"],
                    "version": bundle["package"]["version"],
                    "source_repository": repository,
                    "source_revision": "sha256:"
                    + bundle["provenance"]["sourceArchiveDigest"]["value"],
                    "content_digest": digest(bundle_path),
                    "authority_ids": [policy["id"]],
                    "bundle_path": "forms.json",
                }
            ],
        },
    )
    bindings = root / "native"
    prepare(
        SimpleNamespace(
            fixture_config=Path(original["fixture_config"]),
            control_manifest=Path(original["cycles"]["control_manifest"]),
            output=bindings,
            worker=Path(previous["executable"]),
            fencing_probe=Path(original["cycles"]["fencing_probe"]),
            profile=selected,
            patch_manifest=Path(previous["patch_manifest"]),
            catalog_queries=Path(previous["catalog_queries"]),
            default_datastore=original["cycles"]["default_datastore"],
            share=next(iter(shares)),
        )
    )
    settings = dict(
        previous,
        format="openmis.forms-scenarios/1",
        record_operations=True,
        native_bindings=str(bindings / "scenarios.json"),
        profile=str(selected),
        inspection=str(bindings / "inspection.json"),
        ui=str(args.ui),
        evidence_root=str(root / "evidence"),
        catalogs=previous["catalogs"] + [str(catalog)],
    )
    authority = json.loads(json.dumps(previous["authorities"][-1]))
    authority["policy"].update(policy)
    authority["policy"]["repository_id"] = (
        max(a["policy"]["repository_id"] for a in previous["authorities"]) + 1
    )
    settings["authorities"] = previous["authorities"] + [authority]
    settings["repositories"] = dict(previous["repositories"], **{repository: "native_declarations"})
    private(root / "settings.json", json.dumps(settings, indent=2) + "\n")
    print("Private guided-form settings prepared:", root / "settings.json")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ("governance-settings", "output", "ui"):
        parser.add_argument("--" + key, type=Path, required=True)
    run(parser.parse_args())


if __name__ == "__main__":
    main()
