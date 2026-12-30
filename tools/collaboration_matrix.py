"""Sequential measured recovery cases, each with its own fenced native generation."""

import os
import uuid
from argparse import Namespace
from datetime import UTC, datetime

from native_fixture import digest, write_json


def run(args, cases, execute):
    selected = args.recovery.split(",")
    if selected == ["all"]:
        selected = sorted(k.removeprefix("recovery-") for k in cases if k.startswith("recovery-"))
    if not selected or len(selected) != len(set(selected)) or len(selected) > 64:
        raise ValueError("Select distinct supported recovery cases")
    if any("recovery-" + case not in cases for case in selected):
        raise ValueError("Recovery selection contains an unsupported case")
    run_id = os.environ.get("OPENMIS_SCENARIO_RUN_ID", "recovery-matrix-" + uuid.uuid4().hex)
    if not args.report or not args.report.is_absolute() or args.report.exists():
        raise ValueError("Recovery matrix requires a fresh absolute report")
    report = {
        "format": "openmis.public-native-recovery-matrix/1",
        "fixture_only": True,
        "compatibility_certified": False,
        "state": "running",
        "run_id": run_id,
        "started_at": datetime.now(UTC).isoformat(),
        "selected_cases": selected,
        "cases": [],
    }
    original = os.environ.get("OPENMIS_SCENARIO_RUN_ID")
    try:
        for index, case in enumerate(selected):
            child_id = f"{run_id}-{index:02}"
            os.environ["OPENMIS_SCENARIO_RUN_ID"] = child_id
            child = args.report.parent / (child_id + ".json")
            measured = execute(
                Namespace(settings=args.settings, recovery=case, report=child, browser=False)
            )
            assert measured["state"] == "passed" and measured["run_id"] == child_id
            report["cases"].append(
                {
                    "case": case,
                    "state": measured["state"],
                    "report": str(child),
                    "sha256": digest(child),
                }
            )
            write_json(args.report.with_suffix(".progress.json"), report)
        report["state"] = "passed"
    except BaseException as error:
        report.update(state="failed", failure_type=type(error).__name__)
        raise
    finally:
        if original is None:
            os.environ.pop("OPENMIS_SCENARIO_RUN_ID", None)
        else:
            os.environ["OPENMIS_SCENARIO_RUN_ID"] = original
        report["finished_at"] = datetime.now(UTC).isoformat()
        write_json(args.report, report)
