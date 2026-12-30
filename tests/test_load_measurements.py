"""Load evidence retains failures and scheduled arrivals instead of hiding overload."""

import importlib
from collections import Counter
from pathlib import Path

import pytest


@pytest.fixture
def measured(monkeypatch):
    monkeypatch.syspath_prepend(str(Path(__file__).parents[1] / "tools"))
    return importlib.import_module("load_measurements")


def test_fast_failures_cannot_pass_a_latency_target(measured):
    samples = measured.Measurements({"browse_detail": 2000}, 95)
    for _ in range(18):
        samples.observe("browse_detail", 10_000_000, True)
    for _ in range(2):
        samples.observe("browse_detail", 1_000_000, False)
    result = samples.summary()
    row = result["interactions"]["browse_detail"]
    assert row["count"] == 20 and row["errors"] == 2
    assert row["p95_ms"] == 10
    assert row["successful_within_target_percent"] == 90
    assert result["latency_targets_passed"] is False


def test_slow_failed_requests_and_scheduler_delay_remain_in_percentiles(measured):
    samples = measured.Measurements({"mutation": 2000}, 95)
    for _ in range(19):
        samples.observe("mutation", 1_000_000, True)
    samples.observe("mutation", 5_000_000_001, False, retries=2, scheduled_delay_ns=3_000_000_000)
    row = samples.summary()["interactions"]["mutation"]
    assert row["count"] == 20 and row["p99_ms"] == 5001
    assert row["max_ms"] == 5001 and row["retries"] == 2
    assert row["scheduler_delay_max_ms"] == 3000
    assert row["successful_within_target_percent"] == 95


def test_empty_or_invalid_measurements_never_pass(measured):
    samples = measured.Measurements({"typed_search": 3000}, 95)
    assert samples.summary()["latency_targets_passed"] is False
    for elapsed in [-1, float("nan"), True]:
        with pytest.raises(ValueError):
            samples.observe("typed_search", elapsed, True)


def test_scaled_schedule_preserves_offered_rate_mix_and_all_sessions(monkeypatch):
    monkeypatch.syspath_prepend(str(Path(__file__).parents[1] / "tools"))
    module = importlib.import_module("load_schedule")
    schedule = module.Schedule(
        sessions=500,
        rate=100,
        duration_seconds=1200,
        mix={
            "browse_detail": 50,
            "typed_search": 25,
            "mutation": 15,
            "operation_file_metadata": 10,
        },
        seed=7,
    )
    arrivals = list(schedule.arrivals(start_ns=1000))
    assert len(arrivals) == 120_000
    assert arrivals[0].scheduled_ns == 1000
    assert arrivals[-1].scheduled_ns == 1_199_990_001_000
    assert len({a.session for a in arrivals}) == 500
    assert Counter(a.kind for a in arrivals) == {
        "browse_detail": 60_000,
        "typed_search": 30_000,
        "mutation": 18_000,
        "operation_file_metadata": 12_000,
    }
    assert len({a.kind for a in arrivals if a.session == 0}) == 4
    assert list(schedule.arrivals(start_ns=1000)) == arrivals
