"""Copy native auxiliary databases into an existing isolated write-test cluster.

The active Java reference is read only through pg_dump. Each invocation creates
fresh templates; it never replaces existing databases or changes writer ownership.
"""

import argparse
import json
import uuid
from pathlib import Path
from urllib.parse import urlsplit, urlunsplit

from compatibility_fixture import CycleFixture
from compatibility_reference import verify_installed_reference
from control_fixture import control_fixture
from model_write_fixture import sql
from native_fixture import digest, load_config, write_json


def run(args):
    if any(not p.is_absolute() for p in vars(args).values()):
        raise ValueError("Every fixture input and output path must be absolute")
    if args.manifest.exists():
        raise ValueError("Select a fresh manifest to preserve existing fixture evidence")
    meta = json.loads(args.copy_manifest.read_text())
    if (
        meta.get("state") != "ready"
        or meta.get("fixture_only") is not True
        or meta.get("coordinator_ready") is not True
        or meta.get("native_database") != "openmis_model_native"
        or meta.get("native_owner") != "model_owner"
    ):
        raise ValueError("An explicitly prepared isolated metadata copy is required")
    reference = CycleFixture(load_config(args.reference_config))
    profile, patch = (json.loads(p.read_text()) for p in (args.profile, args.patch_manifest))
    before = verify_installed_reference(reference, profile, patch)
    root = Path(meta["root"])
    control = control_fixture(
        reference, root, meta["container_name"].removesuffix("-db"), meta["native_mount"]
    )
    report = {
        "format": "openmis.file-write-fixture/1",
        "state": "copying",
        "fixture_only": True,
        "compatibility_certified": False,
        "copy_manifest": str(args.copy_manifest),
        "reference_before": before,
        "templates": {},
    }
    write_json(args.manifest, report)
    unique = uuid.uuid4().hex
    endpoint = urlsplit(Path(meta["native_url_file"]).read_text().strip())
    if endpoint.password:
        control.secret_values.append(endpoint.password)
    for kind, native in (("messages", "messages_prod"), ("pathinfo", "pathinfo_prod")):
        target = f"afs_{kind}_{unique}"
        dumped = reference.engine(
            [
                "exec",
                "--user",
                "999:999",
                reference.prefix + "-db",
                "pg_dump",
                "-h",
                reference.mount + "/socket",
                "-U",
                "fixture_operator",
                "--no-owner",
                "--no-privileges",
                native,
            ]
        )
        copy = root / "private" / (target + ".sql")
        copy.write_text(dumped.stdout)
        copy.chmod(0o600)
        sql(control, meta["port"], "postgres", f"CREATE DATABASE {target} OWNER model_owner;\n")
        sql(control, meta["port"], target, "SET ROLE model_owner;\n" + dumped.stdout)
        sql(
            control,
            meta["port"],
            target,
            f"GRANT CONNECT ON DATABASE {target} TO model_writer; GRANT USAGE ON SCHEMA public TO model_writer; GRANT SELECT,INSERT,UPDATE,DELETE ON ALL TABLES IN SCHEMA public TO model_writer; GRANT USAGE,SELECT,UPDATE ON ALL SEQUENCES IN SCHEMA public TO model_writer; GRANT EXECUTE ON FUNCTION pg_control_system() TO model_writer;\n",
        )
        control.write_private(
            target + ".url", urlunsplit(endpoint._replace(path="/" + target)) + "\n"
        )
        report["templates"][kind] = {
            "database": target,
            "native_database": native,
            "url_file": str(root / "private" / (target + ".url")),
            "dump_sha256": digest(copy),
        }
        write_json(args.manifest, report)
    after = verify_installed_reference(reference, profile, patch)
    if after != before:
        raise ValueError("Reference changed during auxiliary fixture provisioning")
    report.update(state="ready", reference_after=after)
    write_json(args.manifest, report)
    print("Prepared fresh isolated auxiliary templates; native reference ownership unchanged")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("reference-config", "copy-manifest", "profile", "patch-manifest", "manifest"):
        parser.add_argument("--" + name, type=Path, required=True)
    run(parser.parse_args())


if __name__ == "__main__":
    main()
