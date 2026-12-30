"""A later integrity failure cannot erase a completed timed measurement."""

import asyncio
import importlib
from contextlib import nullcontext
from pathlib import Path
from types import SimpleNamespace

import pytest


def test_effect_failure_retains_the_completed_measurement(monkeypatch, tmp_path):
    monkeypatch.syspath_prepend(str(Path(__file__).parents[1] / "tools"))
    workload = importlib.import_module("load_workload")

    class Clients:
        generation = ("installation", "4")
        rows = [[object()]]

        async def open(self, _plan):
            pass

        async def __aenter__(self):
            return self

        async def __aexit__(self, *_args):
            pass

    class Monitor:
        def __init__(self, *_args):
            self.stopped = asyncio.Event()

        def sample(self):
            return {}

        async def run(self):
            await self.stopped.wait()

        def summary(self):
            return {"state": "measured"}

    async def drain():
        return {"state": "drained"}

    async def window(_schedule, _perform, record, **_kwargs):
        record(
            dict(
                kind="browse_detail",
                succeeded=True,
                elapsed_ns=10,
                retries=0,
                scheduled_delay_ns=0,
                http_errors={},
                problem_codes={},
            )
        )
        return {"started_monotonic_ns": 0, "deadline_monotonic_ns": 1, "offered": 1}

    def effects(*_args):
        raise ValueError("Independent effect verification failed")

    native = SimpleNamespace(
        generation=lambda: {"id": "installation", "epoch": "4"},
        rows=lambda query, **_kwargs: (
            [{"system_identifier": "system"}] if "pg_control_system" in query else [{"count": 0}]
        ),
        effects=effects,
    )
    monkeypatch.setattr(workload, "Process", lambda _settings: nullcontext(object()))
    monkeypatch.setattr(workload, "Clients", lambda _bindings: Clients())
    monkeypatch.setattr(workload, "Native", lambda _bindings: native)
    monkeypatch.setattr(workload, "Monitor", Monitor)
    monkeypatch.setattr(
        workload,
        "Interactions",
        lambda *_args: SimpleNamespace(perform=None, drain=drain, live=[True]),
    )
    monkeypatch.setattr(workload, "run_window", window)
    plan = dict(
        warmup_seconds=0,
        measurement_seconds=1,
        sessions=1,
        operations_per_second=1,
        mix_percent={
            "browse_detail": 50,
            "typed_search": 25,
            "mutation": 15,
            "operation_file_metadata": 10,
        },
        latency_targets_ms={"browse_detail": 2000},
        required_success_within_target_percent=95,
        terminate_replica_at_measurement_second=None,
    )
    bindings = dict(
        apis=[],
        metrics={"processes": []},
        inventory={},
        settings={"seed": 1},
        seed_receipt={"installation_id": "installation", "epoch": 4, "system_identifier": "system"},
    )
    report = {"run_id": "controlled-test", "measurement_window_completed": False}
    with pytest.raises(ValueError, match="Independent effect"):
        asyncio.run(workload.execute(plan, bindings, tmp_path, report))
    assert report["measurement_performed"] is True
    assert report["measurement"]["offered"] == 1
    assert report["measurement_window_completed"] is True
    assert "effects" not in report
