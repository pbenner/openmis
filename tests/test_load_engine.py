"""Open-loop overload and uncertain work remain observable load failures."""

import asyncio
import importlib
from pathlib import Path

import pytest


@pytest.fixture
def engine(monkeypatch):
    monkeypatch.syspath_prepend(str(Path(__file__).parents[1] / "tools"))
    return importlib.import_module("load_engine")


def schedule(engine, sessions=1):
    return engine.Schedule(
        sessions=sessions,
        rate=20,
        duration_seconds=1,
        seed=3,
        mix={
            "browse_detail": 50,
            "typed_search": 25,
            "mutation": 15,
            "operation_file_metadata": 10,
        },
    )


def test_overloaded_sessions_do_not_reduce_the_reported_arrival_rate(engine):
    rows = []

    async def perform(*_args):
        await asyncio.sleep(0.16)
        return {"succeeded": True, "retries": 0}

    result = asyncio.run(engine.run_window(schedule(engine), perform, rows.append))
    assert result["offered"] == len(rows) == 20
    assert result["offered_per_second"] == 20
    assert any(r.get("error") == "session_busy" for r in rows)
    assert all(r["elapsed_ns"] >= r["scheduled_delay_ns"] >= 0 for r in rows)
    assert sum(r["succeeded"] for r in rows) + sum(not r["succeeded"] for r in rows) == 20


def test_timeout_is_recorded_without_inventing_server_cancellation(engine):
    rows, entered = [], []

    async def perform(session, index, kind, progress):
        entered.append(index)
        await asyncio.sleep(0.1)
        return {"succeeded": True, "retries": 0}

    asyncio.run(engine.run_window(schedule(engine, 2), perform, rows.append, timeout_seconds=0.01))
    assert len(entered) == len(rows) == 20
    assert all(not row["succeeded"] and row["error"] == "TimeoutError" for row in rows)
    assert all("cancelled_server_work" not in row for row in rows)


def test_api_loss_is_one_observed_action_inside_the_measurement_window(engine):
    rows, losses = [], []

    async def perform(*_args):
        return {"succeeded": True, "retries": 0}

    async def terminate():
        losses.append(True)
        return {"pid": 123, "signal": "SIGKILL"}

    result = asyncio.run(
        engine.run_window(
            schedule(engine, 2), perform, rows.append, loss_at=0.3, terminate=terminate
        )
    )
    assert losses == [True] and result["replica_loss"]["signal"] == "SIGKILL"
    assert 0.3 <= result["replica_loss"]["measurement_offset_seconds"] < 0.6
    assert len(rows) == 20 and all(row["succeeded"] for row in rows)
