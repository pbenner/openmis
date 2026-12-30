"""Merge complete, independently isolated graphical runs without discarding failed attempts."""

import argparse
from datetime import UTC, datetime
from pathlib import Path

from compatibility_scenarios import load
from native_fixture import digest, write_json
from us7_graphical_evidence import CASES


def collect(args):
    if args.output.exists():
        raise ValueError("Select a fresh combined graphical matrix output")
    manifest = load(args.root / "fixtures/manifests/client-environments.json")
    expected = {(e["id"], case) for e in manifest["environments"] for case in CASES}
    cases, attempts, inputs, seen, fixtures = [], [], [], set(), set()
    for path in args.matrix:
        value = load(path)
        if value.get("state") != "passed":
            raise ValueError("Graphical run remains incomplete or failed: " + str(path))
        assert value["format"] == "openmis.us7-graphical-matrix/1"
        assert value["fixture_only"] is True and value["compatibility_certified"] is False
        ready_path = path.parent / "ready.json"
        ready = load(ready_path)
        assert ready["state"] == "prepared" and ready["fixture_only"] is True
        assert ready["compatibility_certified"] is False
        fixture_path = Path(ready["fixture_config"])
        assert fixture_path not in fixtures
        fixtures.add(fixture_path)
        launch_path = path.parent / "inputs.json"
        launch = load(launch_path)
        fonts = launch.get("font_configuration")
        if fonts is not None:
            assert fonts["sandbox_disabled"] is False
            for name, sha in fonts["fonts"].items():
                assert digest(args.root / name) == sha
        for row in value["cases"]:
            pair = row["environment"], row["case"]
            if pair not in expected or pair in seen:
                raise ValueError("Unknown or repeated graphical case: " + repr(pair))
            report_path = Path(row["report"])
            assert row["exit_code"] == 0 and digest(report_path) == row["sha256"]
            report = load(report_path)
            assert report["state"] == "passed" and report["source_stable"] is True
            assert (
                report["case"] == row["case"] and report["environment"]["id"] == row["environment"]
            )
            seen.add(pair)
            cases.append(row)
        attempts.extend(value["attempts"])
        inputs.append(
            {
                "path": str(path),
                "sha256": digest(path),
                "fixture_preparation": str(ready_path),
                "fixture_preparation_sha256": digest(ready_path),
                "launch_inputs": str(launch_path),
                "launch_inputs_sha256": digest(launch_path),
                "browser_environment": launch.get("browser_environment", {}),
                "font_configuration": fonts,
            }
        )
    if seen != expected:
        raise ValueError(
            "Graphical matrix incomplete: " + str(len(expected - seen)) + " cases remain"
        )
    result = {
        "format": "openmis.us7-graphical-matrix/1",
        "state": "passed",
        "fixture_only": True,
        "compatibility_certified": False,
        "cases": sorted(cases, key=lambda r: (r["environment"], r["case"])),
        "attempts": attempts,
        "source_matrices": inputs,
        "independent_native_fixtures": len(fixtures),
        "finished_at": datetime.now(UTC).isoformat(),
    }
    write_json(args.output, result)
    print("Complete graphical matrix:", len(cases), "cases;", len(fixtures), "isolated fixtures")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parents[1])
    parser.add_argument("--matrix", type=Path, action="append", required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    args.root, args.output = args.root.absolute(), args.output.absolute()
    args.matrix = [p.absolute() for p in args.matrix]
    collect(args)
