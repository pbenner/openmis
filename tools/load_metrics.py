"""Bounded process, pool, queue and host observations with explicit scopes."""

import asyncio
import json
import os
import platform
import stat
import time
from pathlib import Path

from load_processes import counters


def pool_sample(binding):
    path = Path(binding["path"])
    if not path.is_absolute():
        raise ValueError("An absolute pool observation path is required")
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    with os.fdopen(fd, "rb") as stream:
        metadata = os.fstat(stream.fileno())
        if not stat.S_ISREG(metadata.st_mode) or metadata.st_mode & 0o077:
            raise ValueError("Pool observations must be private")
        stream.seek(max(0, metadata.st_size - 65_536))
        lines = stream.read(65_536).split(b"\n")
    if len(lines) < 2 or not lines[-2]:
        raise ValueError("A complete pool observation is required")
    value = json.loads(lines[-2])
    if (
        value.get("format") != "openmis.load-pools/1"
        or value.get("pid") != binding["reported_pid"]
        or not 0 <= time.time_ns() // 1_000_000 - value["unix_ms"] <= 15_000
    ):
        raise ValueError("Pool observation identity or freshness changed")
    for key in ("native", "service_control", "http_control"):
        pool = value.get(key)
        if pool is None and key == "http_control":
            continue
        if (
            not isinstance(pool, dict)
            or set(pool) != {"connections", "idle", "capacity"}
            or any(type(v) is not int or v < 0 for v in pool.values())
            or not pool["capacity"]
            or pool["connections"] > pool["capacity"]
        ):
            raise ValueError("Invalid observed pool occupancy")
        # SQLx's two atomic counters are sampled independently; an idle count
        # can briefly exceed the observed size during pool resizing.
        pool["sampled_full"] = pool["connections"] == pool["capacity"] and pool["idle"] == 0
    return dict(value, host_pid=binding["pid"])


def host(storage_paths):
    disks = []
    for line in Path("/proc/diskstats").read_text().splitlines():
        fields = line.split()
        if len(fields) >= 14:
            disks.append(
                {
                    "major": int(fields[0]),
                    "minor": int(fields[1]),
                    "device": fields[2],
                    "reads": int(fields[3]),
                    "read_sectors_512": int(fields[5]),
                    "read_ms": int(fields[6]),
                    "writes": int(fields[7]),
                    "write_sectors_512": int(fields[9]),
                    "write_ms": int(fields[10]),
                    "in_flight": int(fields[11]),
                    "busy_ms": int(fields[12]),
                    "weighted_busy_ms": int(fields[13]),
                }
            )
    filesystems = []
    for value in storage_paths:
        path = Path(value)
        if not path.is_absolute() or not path.is_dir() or path.is_symlink():
            raise ValueError("An explicit existing storage root is required")
        info, metadata = os.statvfs(path), path.stat()
        filesystems.append(
            {
                "path": str(path),
                "major": os.major(metadata.st_dev),
                "minor": os.minor(metadata.st_dev),
                "capacity_bytes": info.f_blocks * info.f_frsize,
                "available_bytes": info.f_bavail * info.f_frsize,
            }
        )
    return {
        "scope": "whole-host-not-dedicated-resources",
        "kernel": platform.release(),
        "cpu_count": os.cpu_count(),
        "cpu": Path("/proc/stat").read_text(),
        "memory": counters(Path("/proc/meminfo")),
        "diskstats": disks,
        "filesystems": filesystems,
        "network_counters": Path("/proc/net/dev").read_text(),
        "pressure": {
            kind: (Path("/proc/pressure") / kind).read_text() for kind in ("cpu", "io", "memory")
        },
    }


class Monitor:
    def __init__(self, settings, processes, native, write):
        self.settings, self.processes, self.native, self.write = settings, processes, native, write
        self.samples, self.errors, self.elapsed_max = 0, 0, 0
        self.phase = "preflight"
        self.stopped = asyncio.Event()

    def sample(self):
        began = time.monotonic_ns()
        phase = self.phase
        processes = []
        for process in self.processes:
            value = process.sample()
            if process.expected["role"] in {"database", "generator"}:
                value["descendants"] = process.descendants()
            processes.append(value)
        dead = {p.pid for p in self.processes if p.terminated}
        pools = [
            pool_sample(binding) for binding in self.settings["pools"] if binding["pid"] not in dead
        ]
        return {
            "at_monotonic_ns": began,
            "phase": phase,
            "processes": processes,
            "pools": pools,
            "host": host(self.settings["storage_paths"]),
            "database": self.native.sample(),
            "collection_ns": time.monotonic_ns() - began,
        }

    async def run(self):
        while not self.stopped.is_set():
            began = time.monotonic()
            try:
                sample = await asyncio.to_thread(self.sample)
                self.elapsed_max = max(self.elapsed_max, sample["collection_ns"])
                self.write(sample)
                self.samples += 1
            except Exception as error:
                self.errors += 1
                self.write(
                    {
                        "at_monotonic_ns": time.monotonic_ns(),
                        "phase": self.phase,
                        "error": type(error).__name__,
                    }
                )
            remaining = max(
                0.001, self.settings["sample_interval_seconds"] - (time.monotonic() - began)
            )
            try:
                await asyncio.wait_for(self.stopped.wait(), timeout=remaining)
            except TimeoutError:
                pass

    def summary(self):
        return {
            "samples": self.samples,
            "errors": self.errors,
            "collection_max_ns": self.elapsed_max,
            "sampling_interval_seconds": self.settings["sample_interval_seconds"],
            "sampled_peaks_are_lower_bounds": True,
            "state": "measured" if self.samples and not self.errors else "failed",
        }
