"""Prepare a fresh patched physical native copy for load diagnostics or evaluation."""

import argparse
import fcntl
import json
from pathlib import Path
from types import SimpleNamespace

from apply_openbis_history_patch import apply
from compatibility_fixture import CycleFixture, load_config, private
from compatibility_fixture import prepare as clone
from compatibility_reference import verify_installed_reference
from compatibility_scenarios import load
from compatibility_setup import candidate_profile
from compatibility_setup import prepare as bind
from control_fixture import prepare as control
from native_fixture import digest, write_json


def prepare(args):
    if not args.fixture_only or not args.root.is_absolute() or args.root.exists():
        raise ValueError("An explicit fresh absolute load-fixture root is required")
    settings = load(args.scenario_settings)
    patch = load(Path(settings["patch_manifest"]))
    patch_build = args.patch_build_manifest
    if not patch_build.is_absolute() or digest(patch_build) != patch["build_manifest_sha256"]:
        raise ValueError("The measured patch build manifest does not match the candidate profile")
    original = load(Path(settings["native_bindings"]))
    source = load_config(args.source_config)
    if not args.worker.is_absolute() or not args.worker.is_file():
        raise ValueError("An existing absolute frozen fixture worker is required")
    args.root.mkdir(mode=0o700)
    settings["profile"] = str(candidate_profile(Path(settings["profile"]), args.root, "load"))
    native = args.root / "native"
    with (source["output_root"] / "private/load-copy.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        clone(
            SimpleNamespace(
                reference_config=args.source_config,
                output=native,
                container_name=args.prefix,
                native_mount=args.mount,
                fixture_only=True,
            )
        )
    apply(
        SimpleNamespace(
            fixture_config=native / "fixture.json",
            patch_manifest=patch_build,
            catalog_queries=Path(settings["catalog_queries"]),
            evidence=args.root / "patch",
            fixture_only=True,
        )
    )
    reference = CycleFixture(load_config(native / "fixture.json"))
    credentials = load(native / "private/generation-passwords.json")
    control(
        reference,
        SimpleNamespace(
            output=args.root / "control",
            manifest=args.root / "control.json",
            name=args.prefix + "-control",
            mount=args.control_mount,
            port=args.control_port,
            host_socket=True,
        ),
        legacy_binding=("fixture_legacy_1", credentials["legacy_1"]),
    )
    reader = load(Path(original["read_worker_settings"]))
    shares = {store["share"] for store in reader["storage"]["stores"]}
    if len(shares) != 1:
        raise ValueError("Load preparation requires one explicitly bound incoming share")
    bindings = args.root / "bindings"
    bind(
        SimpleNamespace(
            fixture_config=native / "fixture.json",
            control_manifest=args.root / "control.json",
            output=bindings,
            worker=args.worker,
            fencing_probe=Path(original["cycles"]["fencing_probe"]),
            profile=Path(settings["profile"]),
            patch_manifest=Path(settings["patch_manifest"]),
            catalog_queries=Path(settings["catalog_queries"]),
            default_datastore=original["cycles"]["default_datastore"],
            share=next(iter(shares)),
        )
    )
    settings.update(
        executable=str(args.worker),
        native_bindings=str(bindings / "scenarios.json"),
        inspection=str(bindings / "inspection.json"),
        evidence_root=str(args.root / "evidence"),
        sdk_identity_provider=False,
        access_administration=True,
        record_operations=True,
        session_lifetime_seconds=7200,
        load_metrics=True,
    )
    private(args.root / "native-settings.json", json.dumps(settings, indent=2) + "\n")
    verified = verify_installed_reference(
        reference, load(Path(settings["profile"])), load(Path(settings["patch_manifest"]))
    )
    write_json(
        args.root / "prepared.json",
        {
            "state": "prepared",
            "fixture_only": True,
            "compatibility_certified": False,
            "fixture_config": str(native / "fixture.json"),
            "control_manifest": str(args.root / "control.json"),
            "native_settings": str(args.root / "native-settings.json"),
            "reference": verified,
            "worker": str(args.worker),
            "worker_sha256": digest(args.worker),
            "population_seeded": False,
            "measurement_performed": False,
        },
    )
    print("Fresh physical load fixture prepared: " + str(args.root), flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for field in ("source-config", "scenario-settings", "patch-build-manifest", "worker", "root"):
        parser.add_argument("--" + field, type=Path, required=True)
    for field in ("prefix", "mount", "control-mount"):
        parser.add_argument("--" + field, required=True)
    parser.add_argument("--control-port", type=int, required=True)
    parser.add_argument("--fixture-only", action="store_true", required=True)
    prepare(parser.parse_args())


if __name__ == "__main__":
    main()
