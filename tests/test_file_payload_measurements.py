"""Controlled allocation observations are never native workload evidence."""

import importlib
import json
from pathlib import Path
from types import SimpleNamespace

import pytest


@pytest.fixture
def payload(monkeypatch):
    monkeypatch.syspath_prepend(str(Path(__file__).parents[1] / "tools"))
    return importlib.import_module("files_payload")


def observation(service, uploads=4, downloads=0, peak=524288):
    return {
        "service": service,
        "payload": {
            "scope": "application-payload-component-upper-bounds-since-process-start",
            "upload_ingress_peak_bytes": peak,
            "upload_pipeline_peak_bytes": 262144,
            "upload_per_stream_upper_bound_bytes": peak + 262144,
            "download_per_stream_upper_bound_bytes": 1114112 if downloads else 0,
            "observed_upload_frames": uploads,
            "observed_upload_pipelines": uploads,
            "observed_download_allocation_samples": downloads,
        },
    }


def test_restart_retains_both_processes_and_does_not_add_per_stream_peaks(payload):
    result = payload.summarize([observation(0), observation(1, 8, 10, 1048576)])
    assert result["state"] == "passed"
    assert result["upload_observations"] == 12
    assert result["download_observations"] == 10
    assert result["upload_payload_upper_bound_bytes"] == 1310720
    assert result["download_payload_upper_bound_bytes"] == 1114112
    assert result["services_observed"] == 2


def test_same_process_cumulative_samples_are_not_counted_twice(payload):
    result = payload.summarize([observation(0), observation(0, 9, 3)])
    assert result["upload_observations"] == 9
    assert result["services_observed"] == 1


def test_missing_direction_or_exceeded_budget_cannot_pass(payload):
    assert payload.summarize([])["state"] == "unrun"
    assert payload.summarize([observation(0)])["state"] == "failed"
    assert payload.summarize([observation(0, 8, 10, 16 * 1024**2)])["state"] == "failed"


@pytest.mark.parametrize("corruption", ["scope", "negative", "boolean", "sum", "regression"])
def test_invalid_or_regressing_allocation_observations_are_rejected(payload, corruption):
    first, last = observation(0), observation(0, 8, 10)
    value = last["payload"]
    if corruption == "scope":
        value["scope"] = "whole-process-rss"
    elif corruption == "negative":
        value["observed_upload_frames"] = -1
    elif corruption == "boolean":
        value["observed_download_allocation_samples"] = True
    elif corruption == "sum":
        value["upload_per_stream_upper_bound_bytes"] = 1
    else:
        value["observed_upload_frames"] = 1
    with pytest.raises(ValueError):
        payload.summarize([first, last])


def test_capture_waits_for_a_post_activity_sample_and_preserves_it(payload, monkeypatch, tmp_path):
    now = payload.time.time_ns() // 1_000_000
    fixture = SimpleNamespace(service_number=2, ipc=tmp_path, root=tmp_path, ready={"pid": 35})
    observed, delays = [], []

    def sample(binding):
        observed.append(binding)
        return {"unix_ms": now - 1 if len(observed) == 1 else now + 10000, "host_pid": None}

    monkeypatch.setattr(payload, "pool_sample", sample)
    monkeypatch.setattr(payload.time, "sleep", delays.append)
    result = payload.capture(fixture, "completed")
    assert len(observed) == 2 and delays == [0.1]
    assert observed[0]["reported_pid"] == 35
    assert observed[0]["path"] == str(tmp_path / "service-1/load-pools.jsonl")
    saved = json.loads(Path(result["evidence"]).read_text())
    assert saved["unix_ms"] >= saved["sampled_after_unix_ms"]
    assert saved["service"] == 1 and "host_pid" not in saved
    assert result["evidence_sha256"] == payload.digest(Path(result["evidence"]))


def test_capture_fails_when_the_server_stops_sampling(payload, monkeypatch, tmp_path):
    fixture = SimpleNamespace(service_number=1, ipc=tmp_path, root=tmp_path, ready={"pid": 35})
    ticks = iter([0, 11])
    monkeypatch.setattr(payload.time, "monotonic", lambda: next(ticks))
    monkeypatch.setattr(payload, "pool_sample", lambda _: {"unix_ms": 1})
    with pytest.raises(ValueError, match="stopped advancing"):
        payload.capture(fixture, "completed")
    assert not list(tmp_path.iterdir())
