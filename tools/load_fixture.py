"""Owned API and worker processes within an already physically fenced fixture."""

import json
import os
import signal
import subprocess
import time
from pathlib import Path

from compatibility_fixture import private
from compatibility_scenarios import connections, load
from files_fixture import FilesFixture
from load_processes import Process, identity, stat


def namespace_processes(reference, container):
    value = reference.engine(["inspect", "--format", "{{.State.Pid}}", container]).stdout.strip()
    if not value.isdecimal() or int(value) <= 1:
        raise ValueError("An active owned container PID is required")
    namespace = os.readlink(f"/proc/{value}/ns/pid")
    found = []
    for path in Path("/proc").iterdir():
        if not path.name.isdecimal():
            continue
        try:
            if os.readlink(path / "ns/pid") != namespace:
                continue
            status = (path / "status").read_text()
            inner = [
                int(line.split()[-1]) for line in status.splitlines() if line.startswith("NSpid:")
            ]
            if len(inner) == 1:
                found.append(
                    {
                        "pid": int(path.name),
                        "namespace_pid": inner[0],
                        "name": (path / "comm").read_text().strip(),
                    }
                )
        except (FileNotFoundError, ProcessLookupError, PermissionError):
            continue
    if os.readlink(f"/proc/{value}/ns/pid") != namespace:
        raise ValueError("Owned container namespace changed during process discovery")
    return found


def container_process(reference, container, namespace_pid):
    found = [
        row["pid"]
        for row in namespace_processes(reference, container)
        if row["namespace_pid"] == namespace_pid
    ]
    if len(found) != 1:
        raise ValueError("An exact owned container process identity is required")
    return identity(found[0])


def database_process(reference, container):
    pids = {
        row["pid"] for row in namespace_processes(reference, container) if row["name"] == "postgres"
    }
    parents = [pid for pid in pids if stat(pid)["parent"] not in pids]
    if len(parents) != 1:
        raise ValueError("One independently observed PostgreSQL parent is required")
    return dict(identity(parents[0]), role="database")


class LoadFixture(FilesFixture):
    def __init__(self, settings, root):
        super().__init__(settings, root)
        self.load_apis, self.load_workers = [], []

    def start_broker(self):
        super().start_broker()
        source = self.ipc / "access-authentication.toml"
        target = self.ipc / "load-authentication.toml"
        # Explicit fixture capacity; native identities and grants are unchanged.
        private(
            target,
            "max_sessions_per_identity = 1024\nsession_ttl_seconds = 7200\n" + source.read_text(),
        )
        self.broker_core["access_authentication"] = "/ipc/" + target.name

    def start_load_apis(self, replicas, sessions, *, native_user_name="fixture_observer"):
        if self.load_apis or replicas not in (1, 4) or not 1 <= sessions <= 500:
            raise ValueError("Fresh explicit load replica and session counts are required")
        self.stop()
        self.broker_core["load_profile"] = True
        for index in range(replicas):
            if index == 0:
                self.settings["load_sessions"] = {
                    "native_user_name": native_user_name,
                    "count": sessions,
                    "output": "/ipc/load-sessions.json",
                }
            else:
                self.settings.pop("load_sessions", None)
            number = self.service_number
            self.start()
            expected = dict(
                container_process(self.reference, self.broker, self.ready["pid"]), role="api"
            )
            ready_path = self.root / f"load-api-{index}.json"
            private(
                ready_path,
                json.dumps(dict(self.ready, pid=expected["pid"], namespace_pid=self.ready["pid"]))
                + "\n",
            )
            self.load_apis.append(
                {
                    "process": self.process,
                    "ready": self.ready,
                    "binding": {"ready": str(ready_path), "process": expected},
                    "pool": {
                        "path": str(self.ipc / f"service-{number}/load-pools.jsonl"),
                        "pid": expected["pid"],
                        "reported_pid": self.ready["pid"],
                    },
                }
            )
        self.settings.pop("load_sessions", None)
        self.process, self.ready = self.load_apis[0]["process"], self.load_apis[0]["ready"]
        return [row["binding"] for row in self.load_apis], self.ipc / "load-sessions.json"

    def start_load_workers(self):
        if self.load_workers or self.writer is None:
            raise ValueError("Load workers require one active owned fixture generation")
        original = connections(self.worker_settings, Path(self.writer["settings"]).parent)
        for index in range(2):
            ready = self.ipc / f"load-worker-{index}-ready.json"
            metrics = self.ipc / f"load-worker-{index}-pools.jsonl"
            config = self.ipc / f"load-worker-{index}-settings.json"
            private(
                config,
                json.dumps(
                    {
                        "format": "openmis.governance-worker/1",
                        "fixture_only": True,
                        "core": self.broker_core,
                        "action": {
                            "kind": "load_dispatch",
                            "participants": original["mutation"]["participants"],
                            "main_resource": original["mutation"]["main_resource"],
                            "ready_file": "/ipc/" + ready.name,
                            "pool_metrics_file": "/ipc/" + metrics.name,
                        },
                    }
                )
                + "\n",
            )
            environment = dict(os.environ, **self.reference.config["container_env"])
            with (self.root / f"load-worker-{index}.log").open("xb") as log:
                process = subprocess.Popen(
                    self.reference.config["container_command"]
                    + [
                        "exec",
                        self.broker,
                        self.writer["worker"],
                        "governance-worker",
                        "--settings",
                        "/ipc/" + config.name,
                    ],
                    stdin=subprocess.DEVNULL,
                    stdout=log,
                    stderr=subprocess.STDOUT,
                    env=environment,
                )
            deadline = time.monotonic() + 120
            while not ready.is_file() or not ready.stat().st_size:
                if process.poll() is not None or time.monotonic() >= deadline:
                    raise ValueError(
                        "Native load worker startup failed; retain the owned generation"
                    )
                time.sleep(0.1)
            value = load(ready)
            if (
                value["epoch"] != self.writer["epoch"]
                or value["installation_id"] != self.reference.prefix
            ):
                raise ValueError("Native load worker generation differs")
            expected = dict(
                container_process(self.reference, self.broker, value["pid"]), role="worker"
            )
            self.load_workers.append(
                {
                    "process": process,
                    "binding": expected,
                    "pool": {
                        "path": str(metrics),
                        "pid": expected["pid"],
                        "reported_pid": value["pid"],
                    },
                }
            )

    def metric_bindings(self):
        return {
            "format": "openmis.load-metrics/1",
            "fixture_only": True,
            "fixture_config": self.bindings["fixture_config"],
            "control_manifest": str(
                self.reference.root / "private" / f"generation-{self.writer['epoch']}-control.json"
            ),
            "processes": [
                *(row["binding"] for row in self.load_workers),
                database_process(self.reference, self.reference.prefix + "-db"),
                database_process(self.reference, self.control_manifest["container_name"]),
            ],
            "pools": [row["pool"] for row in self.load_apis + self.load_workers],
            "storage_paths": [str(self.reference.root), self.control_manifest["root"]],
            "sample_interval_seconds": 5,
        }

    def stop_load_processes(self):
        for row in self.load_apis:
            self.process, self.ready = row["process"], row["ready"]
            self.stop()
        self.load_apis.clear()
        for row in self.load_workers:
            if row["process"].poll() is None:
                with Process(row["binding"]) as owned:
                    owned.verify()
                    signal.pidfd_send_signal(owned.pidfd, signal.SIGTERM)
            row["process"].wait(timeout=350)
            if row["process"].returncode != 0:
                raise ValueError("Load worker did not drain normally; retain the writer generation")
        self.load_workers.clear()
