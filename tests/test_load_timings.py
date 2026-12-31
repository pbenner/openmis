"""Private dispatch observations must describe each completed measured save once."""

import importlib
import json
from pathlib import Path

import pytest


@pytest.fixture
def timing(monkeypatch, tmp_path):
    monkeypatch.syspath_prepend(str(Path(__file__).parents[1] / "tools"))
    module = importlib.import_module("load_timings")
    journal = tmp_path / "intents.sqlite"
    with module.Journal(journal) as intents:
        for i, phase in enumerate(["warmup", "measurement", "measurement"]):
            intents.db.execute(
                "INSERT INTO intent(key,session,target,revision,body,phase,state,began_ns,operation_id) "
                "VALUES(?,0,'object','v','{}',?,'completed',0,?)",
                (str(i), phase, str(i)),
            )
        intents.db.commit()
    events = [
        {"id": str(i), "point": point, "unix_us": at * 1000}
        for i in range(3)
        for point, at in [("dispatch", 10 * i), ("intent_durable", 30)]
    ]
    rows = [{"id": str(i), "queued": 1000, "prepared": 35000, "completed": 40000} for i in (1, 2)]

    def run():
        for i in (0, 1):
            (tmp_path / f"load-worker-{i}.log").write_text(
                "".join(json.dumps(ev) + "\n" for ev in events if int(ev["id"]) % 2 == i)
            )

        def read(query, *, control):
            assert control and "'0'" not in query
            return rows

        return module.coordinator_timings(tmp_path, journal, read)

    return run, events, rows


def test_timings_join_each_job_before_calculating_percentiles(timing):
    run, _, _ = timing
    result = run()
    assert result["completed_jobs"] == 2
    assert result["intervals_ms"]["queued_to_dispatch"] == {"p50": 9, "p95": 19, "p99": 19}
    assert result["intervals_ms"]["dispatch_to_intent_durable"]["p50"] == 10
    assert result["intervals_ms"]["intent_durable_to_prepared"]["p95"] == 5
    assert result["intervals_ms"]["prepared_to_completed"]["p95"] == 5
    assert result["intervals_ms"]["queued_to_completed"]["p95"] == 39


@pytest.mark.parametrize("problem", ["missing", "duplicate", "reversed", "unmatched", "extra"])
def test_failed_job_timing_evidence_is_never_silently_excluded(timing, problem):
    run, events, rows = timing
    if problem == "missing":
        events.pop()
    elif problem == "duplicate":
        events.append(events[-1])
    elif problem == "reversed":
        events[-1]["unix_us"] = 1
    elif problem == "unmatched":
        rows.pop()
    else:
        rows.append(rows[0])
    with pytest.raises(ValueError):
        run()
