"""Apply the measured history fix to an explicitly selected physical-copy fixture.

This is a maintenance restart of the current native generation, not an ownership
transfer. The downloaded upstream archive and original reference instance stay intact.
"""

import argparse
import json
import os
import shutil
import time
from pathlib import Path

from compatibility_fixture import CycleFixture, load_config
from compatibility_preservation import snapshot
from native_fixture import digest, write_json
from patch_openbis_history import ORIGINAL_SHA256, PATCH_ID


def apply(args):
    for path in (args.fixture_config, args.patch_manifest, args.catalog_queries, args.evidence):
        if not path.is_absolute():
            raise ValueError("Explicit absolute inputs and evidence root are required")
    if not args.fixture_only or args.evidence.exists():
        raise ValueError("Select fixture-only operation and a fresh evidence root")
    reference = CycleFixture(load_config(args.fixture_config))
    preparation = json.loads((reference.root / "preparation.json").read_text())
    if (
        preparation.get("database_copy") != "physical-basebackup"
        or preparation.get("installation") != reference.prefix
    ):
        raise ValueError("Only the prepared physical-copy fixture can be modified")
    manifest = json.loads(args.patch_manifest.read_text())
    patched = Path(manifest["patched"]["path"])
    if (
        manifest["patch_id"] != PATCH_ID
        or manifest["original"]["sha256"] != ORIGINAL_SHA256
        or digest(patched) != manifest["patched"]["sha256"]
    ):
        raise ValueError("Patch identity does not match the measured build")
    targets = sorted((reference.root / "installed").rglob(patched.name))
    if len(targets) != 2 or any(digest(path) != ORIGINAL_SHA256 for path in targets):
        raise ValueError("Expected the two unchanged upstream AS/DSS library copies")
    if reference.rows(
        "postgres",
        "SELECT gid FROM pg_prepared_xacts WHERE database IN ('openbis_prod','messages_prod','pathinfo_prod')",
    ):
        raise ValueError("Native prepared transactions require resolution before maintenance")
    workers = {}
    for family in ("as", "dss", "afs"):
        value = json.loads(reference.engine(["inspect", reference.prefix + "-" + family]).stdout)[0]
        labels = value["Config"]["Labels"]
        if (
            value["State"]["Status"] != "running"
            or labels.get("openmis.installation") != reference.prefix
        ):
            raise ValueError("The selected native worker is not the expected running fixture")
        workers[family] = {"old_id": value["Id"], "epoch": int(labels["openmis.epoch"])}
    if len({v["epoch"] for v in workers.values()}) != 1:
        raise ValueError("Native generation inventory differs")
    args.evidence.mkdir(mode=0o700)
    report = {
        "patch_id": PATCH_ID,
        "fixture_only": True,
        "compatibility_certified": False,
        "maintenance_restart": True,
        "state": "preparing",
        "workers": workers,
        "patched_paths": [str(p) for p in targets],
        "patch_manifest": str(args.patch_manifest),
        "patch_manifest_sha256": digest(args.patch_manifest),
    }

    def save():
        write_json(args.evidence / "installation.json", report)

    queries = json.loads(args.catalog_queries.read_text())

    def measure(name):
        value = snapshot(
            reference,
            queries,
            role="fixture_operator",
            socket=reference.mount + "/socket",
            root=reference.root / "content/store",
        )
        write_json(args.evidence / (name + ".json"), value)
        return value

    save()
    shutil.copyfile(targets[0], args.evidence / "upstream-original.jar")
    report["original_backup_sha256"] = digest(args.evidence / "upstream-original.jar")
    before = measure("before")
    for family in ("afs", "dss", "as"):
        reference.engine(["stop", "--time", "10", workers[family]["old_id"]])
        workers[family]["stopped"] = True
        save()
    report["state"] = "native_stopped"
    save()
    for path in targets:
        temporary = path.with_suffix(".patch-staging")
        with patched.open("rb") as source, temporary.open("xb") as destination:
            shutil.copyfileobj(source, destination)
            destination.flush()
            os.fsync(destination.fileno())
        temporary.chmod(path.stat().st_mode & 0o777)
        os.replace(temporary, path)
        if digest(path) != manifest["patched"]["sha256"]:
            raise ValueError("Installed patch verification failed; native services remain stopped")
    report["state"] = "installed"
    save()
    for family in ("as", "dss", "afs"):
        reference.engine(["rm", workers[family]["old_id"]])
        identity = reference.launch_java(family, reference.prefix, workers[family]["epoch"])
        workers[family]["new_id"] = identity
        save()
        reference.wait_ready(family)
        for _ in range(100):
            cmd = reference.engine(["exec", identity, "cat", "/proc/1/cmdline"]).stdout
            if cmd.startswith("tail\x00"):
                break
            time.sleep(0.1)
        else:
            raise ValueError("Native launcher did not reach its persistent supervisor")
        workers[family]["ready"] = True
        save()
        print(f"Patched native {family} ready", flush=True)
    after = measure("after")
    if before["schema"] != after["schema"] or before["history"] != after["history"]:
        raise ValueError("Native schema or stored history changed during the patch")
    marker = "deleteDatasetsAlreadyDeletedFromApplicationServerTaskLastSeen"
    if {k: v for k, v in before["files"].items() if k != marker} != {
        k: v for k, v in after["files"].items() if k != marker
    }:
        raise ValueError("Dataset files changed during the patch")
    report.update(
        state="ready",
        schema_preserved=True,
        history_preserved=True,
        dataset_bytes_preserved=True,
        patched_sha256=manifest["patched"]["sha256"],
        native_api_verification="pending",
    )
    save()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("fixture-config", "patch-manifest", "catalog-queries", "evidence"):
        parser.add_argument("--" + name, required=True, type=Path)
    parser.add_argument("--fixture-only", required=True, action="store_true")
    args = parser.parse_args()
    try:
        apply(args)
    except (OSError, ValueError, RuntimeError) as error:
        parser.exit(1, f"Native patch maintenance stopped: {error}\n")


if __name__ == "__main__":
    main()
