"""Resource observations must be fresh, process-bound and explicitly scoped."""

import importlib
import json
import os
import time
from pathlib import Path

import pytest


@pytest.fixture
def metrics(monkeypatch):
    monkeypatch.syspath_prepend(str(Path(__file__).parents[1] / "tools"))
    return importlib.import_module("load_metrics")


def pool_file(tmp_path):
    path = tmp_path / "pools.jsonl"
    value = {
        "format": "openmis.load-pools/1",
        "pid": os.getpid(),
        "unix_ms": time.time_ns() // 1_000_000,
        "native": {"connections": 4, "idle": 0, "capacity": 4},
        "service_control": {"connections": 2, "idle": 1, "capacity": 4},
        "http_control": None,
    }
    path.write_text(json.dumps(value) + "\n")
    path.chmod(0o600)
    return path, value, {"pid": os.getpid(), "reported_pid": os.getpid(), "path": str(path)}


def test_partially_written_next_sample_does_not_replace_complete_observation(metrics, tmp_path):
    path, _, binding = pool_file(tmp_path)
    with path.open("a") as output:
        output.write('{"format":')
    sample = metrics.pool_sample(binding)
    assert sample["native"]["sampled_full"]
    assert not sample["service_control"]["sampled_full"]


@pytest.mark.parametrize("corruption", ["stale", "identity", "loose"])
def test_invalid_pool_observations_cannot_qualify(metrics, tmp_path, corruption):
    path, value, binding = pool_file(tmp_path)
    if corruption == "stale":
        value["unix_ms"] -= 60_000
    elif corruption == "identity":
        value["pid"] += 1
    else:
        path.chmod(0o644)
    path.write_text(json.dumps(value) + "\n")
    with pytest.raises(ValueError):
        metrics.pool_sample(binding)


def test_real_host_metrics_do_not_claim_dedicated_hardware(metrics, tmp_path):
    value = metrics.host([str(tmp_path)])
    assert value["scope"] == "whole-host-not-dedicated-resources"
    assert value["cpu_count"] > 0 and value["memory"]["MemTotal"] > 0
    assert value["filesystems"][0]["capacity_bytes"] > 0
    assert all(row["read_sectors_512"] >= 0 and row["busy_ms"] >= 0 for row in value["diskstats"])
