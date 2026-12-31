"""Correlate private local worker observations with durable coordinator timestamps."""

import json
import math
from collections import defaultdict
from itertools import pairwise

from load_intents import Journal
from load_native import literal
from native_fixture import digest


def coordinator_timings(root, journal_path, read):
    # The local workers and their private PostgreSQL processes share one host
    # clock. Never derive cross-host durations from unsynchronized wall clocks.
    with Journal(journal_path, reopen=True) as journal:
        jobs = {
            row["operation_id"]: {}
            for row in journal.db.execute(
                "SELECT operation_id FROM intent WHERE phase='measurement' AND state='completed'"
            )
        }
    if not jobs or None in jobs:
        raise ValueError("Completed measured jobs require durable operation IDs")
    logs = {}
    for worker in range(2):
        path = root / f"load-worker-{worker}.log"
        logs[path.name] = digest(path)
        with path.open("rb") as stream:
            for line in stream:
                if not line.startswith(b"{"):
                    continue
                event = json.loads(line)
                job = jobs.get(event.get("id"))
                if job is None:
                    continue
                point = event.get("point")
                if point not in {"dispatch", "intent_durable"} or point in job:
                    raise ValueError("Unexpected or duplicate load worker event")
                job[point] = event.get("unix_us")

    stages = ("queued", "dispatch", "intent_durable", "prepared", "completed")
    pairs = (*pairwise(stages), ("queued", "completed"))
    intervals = defaultdict(list)
    ids = list(jobs)
    for start in range(0, len(ids), 500):
        batch = ids[start : start + 500]
        keys = ",".join(literal(value) for value in batch)
        rows = read(
            "SELECT j.id, (extract(epoch FROM j.created_at)*1000000)::bigint AS queued, "
            "(extract(epoch FROM p.prepared_at)*1000000)::bigint AS prepared, "
            "(extract(epoch FROM o.completed_at)*1000000)::bigint AS completed "
            "FROM openmis_control.job j JOIN openmis_control.operation o ON j.operation_id=o.id "
            "JOIN openmis_control.participant p ON o.id=p.operation_id "
            "WHERE j.state='completed' AND o.state='completed' AND j.kind='update_entity' "
            "AND p.kind='postgresql' AND p.state='committed' AND j.id IN (" + keys + ")",
            control=True,
        )
        if sorted(row["id"] for row in rows) != sorted(batch):
            raise ValueError("Each measured save requires one committed PostgreSQL participant")
        for row in rows:
            values = row | jobs[row["id"]]
            if any(type(values.get(name)) is not int for name in stages):
                raise ValueError("Missing or invalid measured job timestamp")
            for before, after in pairs:
                delta = values[after] - values[before]
                if delta < 0:
                    raise ValueError("Measured job timestamps are out of order")
                intervals[before + "_to_" + after].append(delta)

    result = {}
    for name, durations in intervals.items():
        durations.sort()
        result[name] = {
            f"p{p}": durations[math.ceil(p * len(durations) / 100) - 1] / 1000 for p in (50, 95, 99)
        }
    return {
        "scope": "completed measured saves on a shared host clock, excluding warmup",
        "completed_jobs": len(jobs),
        "worker_log_sha256": logs,
        "intervals_ms": result,
    }
