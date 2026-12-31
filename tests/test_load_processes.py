"""Replica termination is bound to the exact observed process, never just a reused PID."""

import importlib
import os
import subprocess
import sys
from pathlib import Path

import pytest


@pytest.fixture
def processes(monkeypatch):
    monkeypatch.syspath_prepend(str(Path(__file__).parents[1] / "tools"))
    return importlib.import_module("load_processes")


def test_process_observations_measure_real_cpu_memory_and_io(processes):
    identity = processes.identity(os.getpid())
    with processes.Process(identity | {"role": "generator"}) as process:
        value = process.sample()
        assert value["state"] == "running"
        assert value["rss_bytes"] > 0 and value["peak_rss_bytes"] >= value["rss_bytes"]
        assert value["cpu_ticks"] > 0 and value["threads"] >= 1
        assert value["io"]["read_bytes"] >= 0
        with pytest.raises(ValueError, match="API"):
            process.terminate_api()


def test_wrong_start_time_cannot_target_another_process(processes):
    identity = processes.identity(os.getpid())
    identity["start_ticks"] += 1
    with pytest.raises(ValueError, match="identity"):
        processes.Process(identity | {"role": "api"})


def test_api_loss_uses_pidfd_and_preserves_a_measured_exit(processes):
    child = subprocess.Popen([sys.executable, "-c", "import time; time.sleep(60)"])
    try:
        with processes.Process(processes.identity(child.pid) | {"role": "api"}) as process:
            receipt = process.terminate_api()
            assert receipt["pid"] == child.pid and receipt["signal"] == "SIGKILL"
            assert child.wait(timeout=5) == -9
            assert process.sample()["state"] == "terminated_for_load_case"
    finally:
        if child.poll() is None:
            child.terminate()
            child.wait(timeout=5)


@pytest.mark.parametrize("state", ["live", "exiting", "zombie"])
def test_descendant_io_denial_requires_a_confirmed_exit(processes, monkeypatch, state):
    # A PostgreSQL backend can exit between /proc memory and I/O reads. Keep
    # the exited child unreaped so its PID and parent still match the sample.
    with subprocess.Popen(
        [sys.executable, "-c", "import os; os.read(0, 1)"], stdin=subprocess.PIPE
    ) as child:
        original = processes.counters
        read_stat = processes.stat
        denied = []

        def stat(pid):
            observed = read_stat(pid)
            if pid == child.pid and denied and state == "exiting":
                # I/O can become unreadable before /proc/stat shows a zombie.
                observed["process_state"] = "R"
            return observed

        def counters(path):
            if path == Path("/proc") / str(child.pid) / "io":
                if state != "live":
                    child.stdin.close()
                    os.waitid(os.P_PID, child.pid, os.WEXITED | os.WNOWAIT)
                denied.append(path)
                raise PermissionError("descendant I/O")
            return original(path)

        monkeypatch.setattr(processes, "counters", counters)
        monkeypatch.setattr(processes, "stat", stat)
        with processes.Process(processes.identity(os.getpid()) | {"role": "database"}) as db:
            if state != "live":
                sample = db.descendants()
                assert sample["raced_exits"] >= 1
                assert child.pid not in {row["pid"] for row in sample["children"]}
            else:
                with pytest.raises(PermissionError, match="descendant I/O"):
                    db.descendants()
            assert len(denied) == 1
