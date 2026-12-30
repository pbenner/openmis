"""Bind qualified SDK packages to an existing isolated native acceptance fixture."""

import argparse
import json
import os
import shutil
import subprocess
import sys
import zipfile
from pathlib import Path

from compatibility_fixture import private
from compatibility_scenarios import load
from native_fixture import digest, write_json


def prepare(args):
    if not 30 <= args.scenario_timeout_seconds <= 14_400:
        raise ValueError("Scenario timeout must be 30–14400 seconds")
    native, driver = load(args.native_settings), load(args.drivers)
    qualification = load(Path(driver["qualification"]))
    manifest = load(args.packages / "manifest.json")
    if (
        native.get("fixture_only") is not True
        or driver.get("format") != "openmis.sdk-driver/1"
        or qualification.get("state") != "passed"
        or qualification.get("task") != "T138"
        or qualification["build"] != manifest
        or driver["packages"] != manifest["artifacts"]
    ):
        raise ValueError("An isolated native fixture and the same qualified packages are required")
    for key, sha in manifest["artifacts"].items():
        if digest(args.packages / key) != sha:
            raise ValueError("Qualified SDK archive changed")
    for key, sha in (("rust_binary", "rust_sha256"), ("python_source", "python_sha256")):
        if digest(Path(driver[key])) != driver[sha]:
            raise ValueError("SDK driver changed")
    args.output.mkdir(mode=0o700, parents=True, exist_ok=False)
    env = dict(os.environ)
    env.pop("PYTHONPATH", None)
    env["PYTHONNOUSERSITE"] = "1"
    probe = json.loads(
        subprocess.check_output(
            [
                str(args.installed_python),
                "-c",
                "import json,openmis,platform;from importlib.metadata import version;print(json.dumps({'module':openmis.__file__,'version':version('openmis'),'python':platform.python_version()}))",
            ],
            cwd=args.output,
            env=env,
            text=True,
        )
    )
    package = Path(probe["module"]).parent
    assert probe["version"] == manifest["versions"]["python"]
    wheel = next(args.packages / p for p in manifest["artifacts"] if p.endswith(".whl"))
    with zipfile.ZipFile(wheel) as archive:
        members = [
            name
            for name in archive.namelist()
            if name.startswith("openmis/") and not name.endswith("/")
        ]
        assert members
        for name in members:
            if (package.parent / name).read_bytes() != archive.read(name):
                raise ValueError("Installed Python package differs from the qualified wheel")
    executable = args.output / "xtask"
    shutil.copyfile(native["executable"], executable)
    executable.chmod(0o555)
    native.update(
        executable=str(executable),
        access_administration=True,
        sdk_identity_provider=True,
        assessment_profile_id=load(Path(native["profile"]))["id"],
    )
    private(args.output / "native-settings.json", json.dumps(native, indent=2) + "\n")
    wrapper = {
        "format": "openmis.sdk-scenarios/1",
        "fixture_only": True,
        "python": str(args.fixture_python),
        "fixture_settings": str(args.output / "native-settings.json"),
        "driver_manifest": str(args.drivers),
        "installed_python": str(args.installed_python),
        "catalog": str(args.root / "specs/001-openmis-foundation/contracts/openapi.json"),
        "scenario_timeout_seconds": args.scenario_timeout_seconds,
    }
    private(args.output / "settings.json", json.dumps(wrapper, indent=2) + "\n")
    write_json(
        args.output / "preparation.json",
        {
            "state": "prepared",
            "native_acceptance": False,
            "fixture_only": True,
            "executable_sha256": digest(executable),
            "driver_manifest_sha256": digest(args.drivers),
            "installed_python": probe,
            "installed_files_equal_wheel": len(members),
            "wheel_sha256": digest(wheel),
            "qualification_sha256": digest(Path(driver["qualification"])),
            "settings": str(args.output / "settings.json"),
        },
    )
    print("Prepared explicit SDK fixture settings:", args.output / "settings.json")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parents[1])
    for name in ("native-settings", "drivers", "packages", "installed-python", "output"):
        parser.add_argument("--" + name, type=Path, required=True)
    parser.add_argument("--fixture-python", type=Path, default=Path(sys.executable))
    parser.add_argument("--scenario-timeout-seconds", type=int, default=7200)
    args = parser.parse_args()
    for key in vars(args):
        # Preserve Python venv entrypoints: resolving their symlinks loses the environment.
        if isinstance(getattr(args, key), Path):
            setattr(args, key, getattr(args, key).absolute())
    prepare(args)
