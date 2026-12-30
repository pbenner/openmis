"""Run installed typed clients against native files with measured legacy handback."""

import argparse
import fcntl
import json
from datetime import UTC, datetime
from pathlib import Path

from compatibility_reference import verify_installed_reference
from compatibility_scenarios import load
from files_fixture import FilesFixture
from files_smoke import native_readback
from files_smoke import run as smoke
from native_fixture import digest, write_json
from sdk_client_fixture import SDKClient
from ui_proxy import relay


def run(args):
    settings = load(args.settings.resolve())
    if settings.get("fixture_only") is not True:
        raise ValueError("An explicitly isolated native fixture is required")
    root = args.output.resolve()
    root.mkdir(mode=0o700)
    fixture = FilesFixture(settings, root)
    report = {
        "format": "openmis.sdk-native-smoke/1",
        "fixture_only": True,
        "compatibility_certified": False,
        "state": "running",
        "surface": args.surface,
        "started_at": datetime.now(UTC).isoformat(),
        "executable_sha256": digest(fixture.executable),
        "driver": load(args.driver.resolve()),
        "reference": verify_installed_reference(
            fixture.reference,
            load(Path(settings["profile"])),
            load(Path(settings["patch_manifest"])),
        ),
    }
    evidence = Path(settings["evidence_root"])
    evidence.mkdir(parents=True, exist_ok=True, mode=0o700)
    with (evidence / "scenario.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        report["before"] = {"schema": fixture.preserve()["schema"]}
        failure, client = None, None
        try:
            fixture.enter()
            with relay(fixture.ready) as bridge:
                client = SDKClient(
                    fixture.ready,
                    "fixture_admin",
                    surface=args.surface,
                    driver=report["driver"],
                    python=args.python.absolute(),
                    relay=bridge,
                    root=root,
                    catalog=json.loads(args.catalog.read_text()),
                )
                try:
                    report["result"] = smoke(fixture, client, 8193)
                finally:
                    report["calls"] = client.calls
                    report["requests"] = bridge.requests
                    report["relay_errors"] = bridge.errors
                    client.close()
        except BaseException as error:
            failure = error
            report["failure_type"] = type(error).__name__
        finally:
            try:
                fixture.leave()
            except BaseException as error:
                report["handback_failure_type"] = type(error).__name__
                if failure is None:
                    failure = error
            report["transitions"] = fixture.cycles.transitions
            if failure is not None:
                report["state"] = "failed"
                write_json(root / "result.json", report)
        if failure is not None:
            raise failure
        report["native_bytes"] = native_readback(fixture, report["result"])
        report["after"] = {"schema": fixture.preserve()["schema"]}
        assert report["before"]["schema"] == report["after"]["schema"]
        report.update(state="passed", finished_at=datetime.now(UTC).isoformat())
        write_json(root / "result.json", report)
    print("Native SDK smoke passed:", root / "result.json")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("settings", "output", "driver", "python", "catalog"):
        parser.add_argument("--" + name, type=Path, required=True)
    parser.add_argument(
        "--surface",
        choices=("rust-async", "rust-blocking", "python-sync", "python-async"),
        required=True,
    )
    run(parser.parse_args())


if __name__ == "__main__":
    main()
