"""Exercise native load assembly on 64 records; never a performance acceptance run."""

import argparse
import asyncio
import json
import sys
import uuid
from pathlib import Path

from compatibility_fixture import private
from compatibility_reference import verify_installed_reference
from compatibility_scenarios import load
from forms_readback import read
from load_fixture import LoadFixture
from load_intents import Journal
from load_output import document
from load_seed import seed
from load_workload import execute
from native_fixture import digest


def run(args):
    settings = load(args.settings)
    if (
        not args.root.is_absolute()
        or args.root.exists()
        or settings.get("fixture_only") is not True
    ):
        raise ValueError("An explicit fresh isolated load smoke root is required")
    args.root.mkdir(mode=0o700)
    fixture = LoadFixture(settings, args.root)
    reference = verify_installed_reference(
        fixture.reference, load(Path(settings["profile"])), load(Path(settings["patch_manifest"]))
    )
    before = fixture.preserve()
    sources = {p.name: digest(p) for p in Path(__file__).parent.glob("load_*.py")}
    report = {
        "format": "openmis.load-smoke/1",
        "state": "failed",
        "fixture_only": True,
        "run_id": str(uuid.uuid4()),
        "scope": "64-record-4-session-20-second-native-runner-smoke",
        "performance_acceptance": False,
        "measurement_performed": False,
        "reference": reference,
        "worker_sha256": digest(fixture.executable),
        "measurement_sources": sources,
    }
    error = None
    try:
        fixture.enter()
        inventory_path, inventory, receipt = seed(fixture, 64)
        apis, sessions_path = fixture.start_load_apis(1, 4)
        fixture.start_load_workers()
        metrics = fixture.metric_bindings()
        metrics_path = args.root / "metrics-settings.json"
        private(metrics_path, json.dumps(metrics) + "\n")
        report["metrics_settings_sha256"] = digest(metrics_path)
        plan = {
            "sessions": 4,
            "record_count": 64,
            "api_replicas": 1,
            "operations_per_second": 4,
            "warmup_seconds": 0,
            "measurement_seconds": 20,
            "mix_percent": {
                "browse_detail": 50,
                "typed_search": 25,
                "mutation": 15,
                "operation_file_metadata": 10,
            },
            "latency_targets_ms": {"browse_detail": 2000, "mutation": 2000, "typed_search": 3000},
            "required_success_within_target_percent": 95,
            "terminate_replica_at_measurement_second": None,
        }
        bindings = {
            "settings": {"seed": 142},
            "apis": [dict(a, ready=load(Path(a["ready"]))) for a in apis],
            "sessions": load(sessions_path),
            "inventory": inventory,
            "seed_receipt": receipt,
            "metrics": metrics,
        }
        output = args.root / "observations"
        output.mkdir(mode=0o700)
        report["plan"] = plan
        report["inventory_sha256"] = digest(inventory_path)
        asyncio.run(execute(plan, bindings, output, report))
        report["workload_target_state"] = report["state"]
        print("Native runner measurement finished; checking normal handback", flush=True)
        fixture.stop_load_processes()
        fixture.leave()
        with Journal(output / "intents.sqlite", reopen=True) as journal:
            expected = {
                row["target"]: json.loads(row["body"])["properties"]["FORMS_NOTES"]["value"]
                for row in journal.db.execute(
                    "SELECT target,body FROM intent WHERE state='completed' AND rowid IN (SELECT max(rowid) FROM intent GROUP BY target)"
                )
            }
        if not expected:
            raise ValueError("Native runner completed no mutations for independent Java readback")
        native = read(fixture.reference, list(expected))
        if any(
            native[target]["properties"]["FORMS_NOTES"] != value
            for target, value in expected.items()
        ):
            raise ValueError("Java readback differs from the measured load mutations")
        after = fixture.preserve()
        if before["schema"] != after["schema"]:
            raise ValueError("Native schemas changed during the load smoke run")
        report.update(
            java_readback=native,
            schema_before=before["schema"],
            schema_after=after["schema"],
            writer_handback_completed=True,
            source_stable=sources
            == {p.name: digest(p) for p in Path(__file__).parent.glob("load_*.py")},
        )
        if not report["source_stable"]:
            raise ValueError("Load smoke sources changed during execution")
        mutations = report["mutations"]
        if (
            mutations["total"] != mutations["completed"]
            or report["effects"]["state"] != "passed"
            or report["resource_measurements"]["state"] != "measured"
            or any(row["successes"] == 0 for row in report["measurement"]["interactions"].values())
        ):
            raise ValueError("Native runner integrity checks did not pass")
        # This reduced smoke checks assembly and native effects. Its latency/error
        # target result remains separately visible, including overload failures.
        report["state"] = "passed"
    except Exception as caught:
        error = caught
        report.update(state="failed", failure_type=type(caught).__name__)
        try:
            fixture.stop_load_processes()
            fixture.leave()
        except Exception as cleanup:
            report["handover_failure_type"] = type(cleanup).__name__
            report["retained_writer_epoch"] = fixture.writer["epoch"] if fixture.writer else None
    finally:
        report["evidence"] = {
            str(p.relative_to(args.root)): digest(p)
            for p in args.root.rglob("*")
            if p.is_file() and p.suffix in {".json", ".jsonl", ".sqlite"}
        }
        document(args.root / "smoke.json", report)
    if error is not None:
        print("Native load smoke failed: " + type(error).__name__, file=sys.stderr)
        raise error
    return report["state"] == "passed"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--settings", type=Path, required=True)
    parser.add_argument("--root", type=Path, required=True)
    raise SystemExit(0 if run(parser.parse_args()) else 1)


if __name__ == "__main__":
    main()
