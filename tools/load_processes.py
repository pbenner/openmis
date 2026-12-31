"""Linux process observations and PID-bound loss of an explicitly owned API replica."""

import hashlib
import os
import select
import signal
import time
from pathlib import Path


def stat(pid):
    fields = (Path("/proc") / str(pid) / "stat").read_text().rsplit(") ", 1)[1].split()
    return {
        "pid": pid,
        "process_state": fields[0],
        "parent": int(fields[1]),
        "start_ticks": int(fields[19]),
        "cpu_ticks": int(fields[11]) + int(fields[12]),
        "threads": int(fields[17]),
        "virtual_bytes": int(fields[20]),
        "rss_bytes": int(fields[21]) * os.sysconf("SC_PAGE_SIZE"),
    }


def identity(pid):
    if type(pid) is not int or pid <= 1:
        raise ValueError("Invalid load process PID")
    value = stat(pid)
    executable = Path("/proc") / str(pid) / "exe"
    metadata = executable.stat()
    with executable.open("rb") as stream:
        sha = hashlib.file_digest(stream, "sha256").hexdigest()
    return {
        "pid": pid,
        "start_ticks": value["start_ticks"],
        "executable_sha256": sha,
        "executable_device": metadata.st_dev,
        "executable_inode": metadata.st_ino,
    }


def counters(path):
    values = {}
    for line in path.read_text().splitlines():
        if ":" not in line:
            continue
        key, value = line.split(":", 1)
        fields = value.split()
        if fields and fields[0].isdecimal():
            values[key] = int(fields[0]) * (1024 if fields[1:] == ["kB"] else 1)
    return values


class Process:
    def __init__(self, expected):
        if expected.get("role") not in {"api", "worker", "database", "generator"}:
            raise ValueError("Explicit load process role required")
        self.pid = expected["pid"]
        self.pidfd = os.pidfd_open(self.pid)
        try:
            observed = identity(self.pid)
            if any(expected.get(key) != value for key, value in observed.items()):
                raise ValueError("Load process identity differs from its owned fixture binding")
            self.expected = dict(expected)
            self.terminated = False
            self.verify()
        except BaseException:
            os.close(self.pidfd)
            raise

    def verify(self):
        observed = stat(self.pid)
        metadata = (Path("/proc") / str(self.pid) / "exe").stat()
        if (
            observed["start_ticks"] != self.expected["start_ticks"]
            or metadata.st_dev != self.expected["executable_device"]
            or metadata.st_ino != self.expected["executable_inode"]
        ):
            raise ValueError("Load process identity changed")
        return observed

    def sample(self):
        if self.terminated:
            return {
                "pid": self.pid,
                "role": self.expected["role"],
                "state": "terminated_for_load_case",
            }
        value = self.verify()
        directory = Path("/proc") / str(self.pid)
        status = counters(directory / "status")
        memory = counters(directory / "smaps_rollup")
        value.update(
            role=self.expected["role"],
            state="running",
            peak_rss_bytes=status["VmHWM"],
            pss_bytes=memory["Pss"],
            io=counters(directory / "io"),
            allowed_cpus=sorted(os.sched_getaffinity(self.pid)),
            clock_ticks_per_second=os.sysconf("SC_CLK_TCK"),
        )
        return value

    def descendants(self):
        """Sample live database children; shared pages are summed as PSS, not RSS.

        Short-lived backends between samples are not visible here. Database
        cumulative counters are collected independently for that reason.
        """
        self.verify()
        observed = {}
        for path in Path("/proc").iterdir():
            if not path.name.isdecimal():
                continue
            try:
                value = stat(int(path.name))
                observed[value["pid"]] = value
            except (FileNotFoundError, ProcessLookupError):
                continue
        owned, added = {self.pid}, True
        while added:
            added = False
            for pid, value in observed.items():
                if pid not in owned and value["parent"] in owned:
                    owned.add(pid)
                    added = True
        children, raced = [], 0
        for pid in sorted(owned - {self.pid}):
            before = observed[pid]
            try:
                directory = Path("/proc") / str(pid)
                try:
                    value = dict(
                        before,
                        pss_bytes=counters(directory / "smaps_rollup")["Pss"],
                        io=counters(directory / "io"),
                    )
                except PermissionError:
                    # The kernel can revoke /proc I/O before stat shows a
                    # zombie. Require a kernel-confirmed exit, including
                    # when the backend is still releasing its address space.
                    fd = os.pidfd_open(pid)
                    try:
                        poller = select.poll()
                        poller.register(fd, select.POLLIN)
                        events = poller.poll(20)
                        if not events or not events[0][1] & select.POLLIN:
                            raise
                    finally:
                        os.close(fd)
                    raced += 1
                    continue
                after = stat(pid)
                if (
                    after["start_ticks"] != before["start_ticks"]
                    or after["parent"] != before["parent"]
                    or after["process_state"] in {"Z", "X"}
                ):
                    raced += 1
                    continue
                children.append(value)
            except (FileNotFoundError, ProcessLookupError):
                raced += 1
        self.verify()
        return {
            "scope": "live-descendants-at-sample",
            "children": children,
            "raced_exits": raced,
            "pss_bytes": sum(child["pss_bytes"] for child in children),
            "cpu_ticks": sum(child["cpu_ticks"] for child in children),
        }

    def terminate_api(self):
        if self.expected["role"] != "api" or self.pid == os.getpid() or self.terminated:
            raise ValueError(
                "Only a distinct, running, explicitly bound API replica may be terminated"
            )
        self.verify()
        signal.pidfd_send_signal(self.pidfd, signal.SIGKILL)
        self.terminated = True
        return {
            "pid": self.pid,
            "start_ticks": self.expected["start_ticks"],
            "signal": "SIGKILL",
            "at_monotonic_ns": time.monotonic_ns(),
        }

    def close(self):
        if self.pidfd is not None:
            os.close(self.pidfd)
            self.pidfd = None

    def __enter__(self):
        return self

    def __exit__(self, *_args):
        self.close()
