"""Observe physical registrations through the sole native writer in fresh owners.

This establishes version-specific facts; it does not certify OpenMIS behavior.
All inputs and output locations are explicit and evidence is never overwritten.
"""

import argparse
import json
import uuid
from pathlib import Path

from compatibility_fixture import CycleFixture
from compatibility_reference import verify_installed_reference
from native_fixture import digest, load_config, write_json
from native_oracle import NativeOracle
from native_transfer_upload import owners, upload
from native_transfer_verify import verify


def run(args):
    for name in ("reference_config", "profile", "patch_manifest", "output"):
        if not getattr(args, name).is_absolute():
            raise ValueError("Every input and output path must be absolute")
    if args.output.exists():
        raise ValueError("Select a fresh output directory to preserve previous observations")
    reference = CycleFixture(load_config(args.reference_config))
    profile, patch = (json.loads(path.read_text()) for path in (args.profile, args.patch_manifest))
    before = verify_installed_reference(reference, profile, patch)
    labels = json.loads(
        reference.engine(
            ["inspect", "--format", "{{json .Config.Labels}}", reference.prefix + "-as"]
        ).stdout
    )
    roles = reference.rows(
        "postgres",
        "SELECT rolname FROM pg_roles WHERE rolcanlogin AND (rolname='fixture_owner' OR rolname ~ '^fixture_(legacy|openmis)_[0-9]+$')",
    )
    if labels["openmis.installation"] != reference.prefix or roles != [
        {"rolname": f"fixture_legacy_{int(labels['openmis.epoch'])}"}
    ]:
        raise ValueError("The fixture must have only its active native writer")
    namespace = "OM_UPLOAD_" + uuid.uuid4().hex[:12].upper()
    oracle = NativeOracle(reference, {"namespace": namespace}, client_directory="client")
    args.output.mkdir(mode=0o700, parents=True)
    report = {
        "format": "openmis.native-upload-observations/1",
        "state": "running",
        "fixture_only": True,
        "compatibility_certified": False,
        "namespace": namespace,
        "native_before": before,
        "observer_helpers": {},
        "cases": {},
    }
    for name in (
        Path(__file__).name,
        "native_transfer_upload.py",
        "native_transfer_catalog.py",
        "native_transfer_verify.py",
        "native_lifecycle_physical.py",
        "native_file_catalog.py",
        "native_oracle.py",
    ):
        helper = Path(__file__).with_name(name)
        (args.output / name).write_bytes(helper.read_bytes())
        report["observer_helpers"][name] = digest(helper)

    def save():
        write_json(args.output / "observations.json", reference.sanitize(report))

    oracle.token = reference.login()
    try:
        selected = owners(oracle, namespace)
        report["owners"] = selected
        save()
        for label, owner in selected.items():
            report["cases"][label] = upload(oracle, namespace, owner, args.datastore)
            save()
        report["native_after"] = verify_installed_reference(reference, profile, patch)
        verify(report)
        report["state"] = "complete"
        save()
    except Exception:
        report["state"] = "failed"
        save()
        raise
    finally:
        oracle.request("logout", [oracle.token])
    print("Native physical uploads observed; OpenMIS compatibility remains uncertified")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("reference-config", "profile", "patch-manifest", "output"):
        parser.add_argument("--" + name, type=Path, required=True)
    parser.add_argument("--datastore", required=True)
    run(parser.parse_args())


if __name__ == "__main__":
    main()
