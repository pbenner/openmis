"""Concurrent public reads and Linux process memory observations during transfers.

RSS includes the whole service, not just stream payloads. These observations do
not by themselves certify the per-stream allocation budget or the load targets.
"""

import os
import threading
import time
from collections import Counter
from contextlib import contextmanager
from pathlib import Path

from files_http import FileClient
from files_payload import capture, summarize
from native_fixture import write_json


class Measurements:
    def __init__(self, fixture):
        self.fixture = fixture
        self.started = time.monotonic()
        self.stopped = threading.Event()
        self.phase = "baseline"
        self.reads, self.memory, self.errors = [], [], []
        self.peaks = {}
        self.payload = []
        value = fixture.reference.engine(
            ["inspect", "--format", "{{.State.Pid}}", fixture.broker]
        ).stdout.strip()
        if not value.isdigit() or int(value) <= 0:
            raise ValueError("An active storage broker PID is required")
        self.namespace = os.readlink(f"/proc/{value}/ns/pid")

    def sample(self):
        # Match the configured broker's PID namespace. Container top requires
        # cgroups, which this isolated fixture intentionally does not create.
        # Never collect command lines, environments or credentials.
        processes = []
        for directory in Path("/proc").iterdir():
            if not directory.name.isdigit():
                continue
            try:
                namespace = os.readlink(directory / "ns/pid")
            except (FileNotFoundError, PermissionError, ProcessLookupError):
                continue
            if namespace != self.namespace:
                continue
            pid = int(directory.name)
            try:
                if (directory / "comm").read_text().strip() != "xtask":
                    continue
                text = (directory / "status").read_text()
            except FileNotFoundError:
                continue  # A dispatched worker may exit between observations.
            if any(
                line.startswith("State:") and line.split()[1] in {"Z", "X"}
                for line in text.splitlines()
            ):
                continue
            values = {}
            for entry in text.splitlines():
                if entry.startswith(("VmRSS:", "VmHWM:")):
                    key, amount, unit = entry.split()
                    assert unit == "kB"
                    values[key.rstrip(":")] = int(amount) * 1024
            if set(values) != {"VmRSS", "VmHWM"}:
                raise ValueError("Missing resident memory counters")
            processes.append({"host_pid": pid, **values})
            self.peaks[pid] = max(self.peaks.get(pid, 0), values["VmHWM"])
        return {
            "elapsed_seconds": time.monotonic() - self.started,
            "phase": self.phase,
            "processes": processes,
            "aggregate_rss_bytes": sum(p["VmRSS"] for p in processes),
        }

    def observe_memory(self):
        try:
            while not self.stopped.is_set():
                self.memory.append(self.sample())
                self.stopped.wait(0.5)
        except Exception as error:
            self.errors.append({"observer": "memory", "error": type(error).__name__})

    def interact(self):
        # A separate public session, connection and principal run throughout the
        # transfer. Service restart interruptions remain explicit observations.
        client = None
        ready = None
        while not self.stopped.is_set():
            started = time.monotonic()
            record = {"elapsed_seconds": started - self.started, "phase": self.phase}
            current = self.fixture.ready
            if current is None:
                record["outcome"] = "service_restart"
            else:
                try:
                    if current is not ready:
                        client = FileClient(current, "fixture_observer")
                        ready = current
                    status, value = client.request(
                        "POST", "/search", {"kinds": ["objects"], "limit": 2}
                    )
                    record.update(
                        status=status, index_status=value.get("page", {}).get("index_status")
                    )
                    if status == 200:
                        assert len(value["items"]) <= 2
                    record["outcome"] = "response"
                except Exception as error:
                    record.update(outcome="transport_error", error=type(error).__name__)
            record["latency_seconds"] = time.monotonic() - started
            record["finished_phase"] = self.phase
            self.reads.append(record)
            self.stopped.wait(0.25)

    def report(self):
        latencies = sorted(r["latency_seconds"] for r in self.reads)
        payload = summarize(self.payload)
        return {
            "memory_kind": "Linux VmRSS/VmHWM for complete native service and dispatcher processes",
            "sampling_interval_seconds": 0.5,
            "initial_aggregate_rss_bytes": self.memory[0]["aggregate_rss_bytes"]
            if self.memory
            else None,
            "payload_allocation_budget_verified": payload["state"] == "passed",
            "payload_allocations": payload,
            "memory_observer_errors": self.errors,
            "process_peak_rss_bytes": self.peaks,
            "peak_aggregate_rss_bytes": max(
                (s["aggregate_rss_bytes"] for s in self.memory), default=0
            ),
            "memory_samples": self.memory,
            "interactive_principal": "fixture_observer",
            "interactive_requests": self.reads,
            "interactive_outcomes": dict(
                Counter(str(r.get("status", r["outcome"])) for r in self.reads)
            ),
            "latency_p95_seconds_all_attempts": latencies[
                min(len(latencies) - 1, int(len(latencies) * 0.95))
            ]
            if latencies
            else None,
        }

    def capture_payload(self, label):
        if self.fixture.settings.get("load_metrics") is True:
            self.payload.append(capture(self.fixture, label))


@contextmanager
def measured(fixture):
    observer = Measurements(fixture)
    observer.memory.append(observer.sample())
    threads = [
        threading.Thread(target=observer.observe_memory, daemon=True),
        threading.Thread(target=observer.interact, daemon=True),
    ]
    for thread in threads:
        thread.start()
    try:
        yield observer
    finally:
        observer.stopped.set()
        for thread in threads:
            thread.join(timeout=125)
        write_json(fixture.root / "large-transfer-measurements.json", observer.report())
        if any(t.is_alive() for t in threads):
            raise ValueError("Transfer measurement observer failed to stop")
