"""Capture real server allocation counters across a transfer service restart."""

import time

from load_metrics import pool_sample
from native_fixture import digest, write_json

BUDGET = 16 * 1024**2
SCOPE = "application-payload-component-upper-bounds-since-process-start"
FIELDS = (
    "upload_ingress_peak_bytes",
    "upload_pipeline_peak_bytes",
    "upload_per_stream_upper_bound_bytes",
    "download_per_stream_upper_bound_bytes",
    "observed_upload_frames",
    "observed_upload_pipelines",
    "observed_download_allocation_samples",
)


def summarize(observations):
    latest = {}
    for row in observations:
        value = row["payload"]
        if (
            value.get("scope") != SCOPE
            or any(type(value.get(k)) is not int or value[k] < 0 for k in FIELDS)
            or value["upload_per_stream_upper_bound_bytes"]
            != value["upload_ingress_peak_bytes"] + value["upload_pipeline_peak_bytes"]
        ):
            raise ValueError("Invalid application payload allocation observation")
        previous = latest.get(row["service"])
        if previous and any(value[k] < previous[k] for k in FIELDS):
            raise ValueError("Process-lifetime payload counters regressed")
        latest[row["service"]] = value
    uploads = sum(v["observed_upload_frames"] for v in latest.values())
    downloads = sum(v["observed_download_allocation_samples"] for v in latest.values())
    upload_peak = max(
        (v["upload_per_stream_upper_bound_bytes"] for v in latest.values()), default=0
    )
    download_peak = max(
        (v["download_per_stream_upper_bound_bytes"] for v in latest.values()), default=0
    )
    passed = (
        uploads > 0 and downloads > 0 and 0 < upload_peak <= BUDGET and 0 < download_peak <= BUDGET
    )
    return {
        "state": "passed" if passed else "failed" if latest else "unrun",
        "scope": SCOPE,
        "excluded": "allocator, TLS, kernel, whole-process RSS and transfer-generator buffers",
        "budget_bytes": BUDGET,
        "services_observed": len(latest),
        "upload_payload_upper_bound_bytes": upload_peak,
        "download_payload_upper_bound_bytes": download_peak,
        "upload_observations": uploads,
        "download_observations": downloads,
        "upload_pipelines": sum(v["observed_upload_pipelines"] for v in latest.values()),
        "observations": observations,
    }


def capture(fixture, label):
    """Wait for a complete sample taken after all preceding transfer activity."""
    service = fixture.service_number - 1
    path = fixture.ipc / f"service-{service}/load-pools.jsonl"
    binding = {"path": str(path), "reported_pid": fixture.ready["pid"], "pid": None}
    after = time.time_ns() // 1_000_000 + 1
    deadline = time.monotonic() + 10
    while True:
        value = pool_sample(binding)
        if value["unix_ms"] >= after:
            break
        if time.monotonic() >= deadline:
            raise ValueError("Server payload observations stopped advancing")
        time.sleep(0.1)
    value.pop("host_pid")  # The ready file identifies the container's PID namespace.
    value.update(service=service, phase=label, sampled_after_unix_ms=after)
    report = fixture.root / f"payload-{label}.json"
    write_json(report, value)
    return dict(value, evidence=str(report), evidence_sha256=digest(report))
