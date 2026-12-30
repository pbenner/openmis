"""Execute a declared native workload; every report retains its measured scope."""

import argparse
import asyncio
import json
import os
import sys
import time
import uuid
from collections import Counter
from contextlib import ExitStack
from pathlib import Path

from load_clients import Clients
from load_configuration import inputs, read_json, validate_plan
from load_engine import run_window
from load_intents import Journal
from load_interactions import Interactions
from load_measurements import Measurements
from load_metrics import Monitor
from load_native import Native
from load_output import Lines, document
from load_processes import Process, identity
from load_schedule import Schedule
from native_fixture import digest


async def execute(plan, bindings, root, report):
    with ExitStack() as stack:
        journal = stack.enter_context(Journal(root / "intents.sqlite"))
        processes = [
            stack.enter_context(Process(p))
            for p in [
                *(a["process"] for a in bindings["apis"]),
                *bindings["metrics"]["processes"],
                dict(identity(os.getpid()), role="generator"),
            ]
        ]
        raw_metrics = stack.enter_context(Lines(root / "metrics.jsonl"))
        native = Native(bindings["metrics"])
        generation = await asyncio.to_thread(native.generation)
        system = (
            await asyncio.to_thread(
                native.rows, "SELECT system_identifier::text FROM pg_control_system()"
            )
        )[0]["system_identifier"]
        seed = bindings["seed_receipt"]
        if (
            seed.get("installation_id") != generation["id"]
            or str(seed.get("epoch")) != generation["epoch"]
            or seed.get("system_identifier") != system
        ):
            raise ValueError("Native seed evidence does not bind this installation and generation")
        pending = await asyncio.to_thread(
            native.rows,
            "SELECT count(*) AS count FROM openmis_control.job WHERE state IN ('queued','running','recovering')",
            control=True,
        )
        if pending[0]["count"]:
            raise ValueError("Existing unresolved work must be settled before a load run")
        monitor = Monitor(bindings["metrics"], processes, native, raw_metrics.write)
        raw_metrics.write(await asyncio.to_thread(monitor.sample))
        async with Clients(bindings) as clients:
            await clients.open(plan)
            if clients.generation != (generation["id"], generation["epoch"]):
                raise ValueError("SDK and independently observed native generations differ")
            interactions = Interactions(
                bindings["inventory"], clients.rows, journal, report["run_id"]
            )
            report["generation"] = {**generation, "system_identifier": system}
            metric_task = asyncio.create_task(monitor.run())
            try:
                for phase, seconds in (
                    ("warmup", plan["warmup_seconds"]),
                    ("measurement", plan["measurement_seconds"]),
                ):
                    if not seconds:
                        continue
                    interactions.phase = monitor.phase = phase
                    histogram = Measurements(
                        plan["latency_targets_ms"], plan["required_success_within_target_percent"]
                    )
                    error_counts, http_errors, problem_codes = Counter(), Counter(), Counter()
                    with Lines(root / (phase + ".jsonl")) as raw:

                        def record(
                            value,
                            raw=raw,
                            histogram=histogram,
                            error_counts=error_counts,
                            http_errors=http_errors,
                            problem_codes=problem_codes,
                        ):
                            raw.write(value)
                            if not value["succeeded"]:
                                error_counts[value.get("error", "unspecified")] += 1
                            http_errors.update(value["http_errors"])
                            problem_codes.update(value["problem_codes"])
                            histogram.observe(
                                value["kind"],
                                value["elapsed_ns"],
                                value["succeeded"],
                                retries=value["retries"],
                                scheduled_delay_ns=value["scheduled_delay_ns"],
                            )

                        schedule = Schedule(
                            sessions=plan["sessions"],
                            rate=plan["operations_per_second"],
                            duration_seconds=seconds,
                            mix=plan["mix_percent"],
                            seed=bindings["settings"]["seed"],
                        )

                        async def terminate():
                            receipt = processes[0].terminate_api()
                            interactions.live[0] = False
                            return receipt

                        if phase == "measurement":
                            report["measurement_performed"] = True
                        window = await run_window(
                            schedule,
                            interactions.perform,
                            record,
                            loss_at=plan["terminate_replica_at_measurement_second"]
                            if phase == "measurement"
                            else None,
                            terminate=terminate,
                        )
                        report[phase] = {
                            **window,
                            **histogram.summary(),
                            "raw_observations": raw.count,
                            "interaction_errors": dict(error_counts),
                            "http_attempt_errors": dict(http_errors),
                            "http_problem_codes": dict(problem_codes),
                        }
                        if phase == "measurement":
                            report["measurement_window_completed"] = True
                    print(
                        f"Load {phase} completed: {window['offered']} offered interactions",
                        flush=True,
                    )
                monitor.phase = "drain"
                report["drain"] = await interactions.drain()

                def verify_effects():
                    with Journal(journal.path, reopen=True) as retained:
                        return native.effects(bindings["inventory"], retained, seed)

                report["effects"] = await asyncio.to_thread(verify_effects)
            finally:
                monitor.stopped.set()
                await metric_task
                report["resource_measurements"] = monitor.summary()
                report["mutations"] = journal.summary()
                if window := report.get("measurement"):
                    start, end = window["started_monotonic_ns"], window["deadline_monotonic_ns"]
                    report["mutations"]["acknowledged_during_measurement"] = journal.db.execute(
                        "SELECT count(*) FROM intent WHERE acknowledged_ns BETWEEN ? AND ?",
                        (start, end),
                    ).fetchone()[0]
                    report["mutations"]["completed_during_measurement"] = journal.db.execute(
                        "SELECT count(*) FROM intent WHERE state='completed' AND finished_ns BETWEEN ? AND ?",
                        (start, end),
                    ).fetchone()[0]
                report["live_apis"] = sum(interactions.live)
        measurement = report.get("measurement", {})
        mutations = report["mutations"]
        offered = measurement.get("offered", 0)
        target_count = (
            plan["operations_per_second"] * plan["measurement_seconds"]
            if plan["operations_per_second"] is not None
            else offered
        )
        report["state"] = (
            "passed"
            if (
                offered > 0
                and offered == target_count
                and measurement.get("active_sessions") == plan["sessions"]
                and measurement.get("latency_targets_passed") is True
                and mutations["total"] == mutations["completed"] == mutations["canonical_readbacks"]
                and mutations["completed"] > 0
                and report["effects"]["state"] == "passed"
                and report["resource_measurements"]["state"] == "measured"
            )
            else "failed"
        )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for field in ("profiles", "plan", "settings", "report"):
        parser.add_argument("--" + field, required=True)
    args = parser.parse_args()
    report_path = Path(args.report)
    root = report_path.with_name(report_path.name + ".evidence")
    report = {
        "format": "openmis.load-measurement/1",
        "state": "failed",
        "fixture_only": True,
        "run_id": str(uuid.uuid4()),
        "measurement_performed": False,
        "measurement_window_completed": False,
        "scope": "interactive-native-workload",
        "transfer_workload": "not_run",
        "performance_acceptance": False,
    }
    try:
        plan = json.loads(args.plan)
        validate_plan(plan, read_json(args.profiles))
        bindings = inputs(args.settings, plan)
        if not report_path.is_absolute() or report_path.exists() or report_path.is_symlink():
            raise ValueError("A fresh absolute load report is required")
        root.mkdir(mode=0o700)
    except Exception as error:
        print("Load preflight rejected: " + type(error).__name__, file=sys.stderr)
        return 1
    report.update(
        plan=plan,
        input_evidence=bindings["evidence"],
        profile_sha256=digest(args.profiles),
        runner_sources={p.name: digest(p) for p in sorted(Path(__file__).parent.glob("load_*.py"))},
    )
    started = time.monotonic()
    try:
        asyncio.run(execute(plan, bindings, root, report))
    except (Exception, KeyboardInterrupt) as error:
        report["state"], report["error"] = "failed", type(error).__name__
    finally:
        report["elapsed_seconds"] = time.monotonic() - started
        report["evidence"] = {p.name: digest(p) for p in sorted(root.iterdir()) if p.is_file()}
        document(report_path, report)
    print("Load report: " + str(report_path), flush=True)
    return 0 if report["state"] == "passed" else 1


if __name__ == "__main__":
    raise SystemExit(main())
