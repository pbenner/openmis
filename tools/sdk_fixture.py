"""Native SDK assembly with an on-demand read-only compatibility observer."""

import json
import os
import socketserver
import threading
from copy import deepcopy
from pathlib import Path

from compatibility_fixture import private
from compatibility_inspection import inspect
from compatibility_reference import LIBRARIES
from compatibility_scenarios import load
from files_fixture import FilesFixture
from native_fixture import digest, write_json


class SDKFixture(FilesFixture):
    def __init__(self, settings, root):
        super().__init__(settings, root)
        self.observer = self.observer_thread = None
        self.inspections = []

    def start_broker(self):
        super().start_broker()
        profile = load(Path(self.settings["profile"]))
        private(self.ipc / "assessment-profile.json", json.dumps(profile) + "\n")
        databases = deepcopy(self.bindings["databases"])
        reads = {
            "main": self.broker_core["native_read"],
            "messages": self.broker_core["records"]["messages"],
            "pathinfo": self.broker_core["files"]["pathinfo"],
        }
        for name, binding in databases.items():
            binding["connection"] = deepcopy(reads[name])
            target = self.ipc / ("assessment-" + name + ".url")
            private(target, Path(binding["connection"]["url_file"]).read_text())
            binding["connection"]["url_file"] = "/ipc/" + target.name
        self.broker_core["sdk_assessment"] = {
            "profile": "/ipc/assessment-profile.json",
            "collector_socket": "/ipc/assessment.sock",
            "databases": databases,
        }
        fixture = self

        class Observer(socketserver.StreamRequestHandler):
            def handle(self):
                request = self.rfile.readline(4097)
                if len(request) > 4096 or not request.endswith(b"\n"):
                    return
                value = json.loads(request)
                if set(value) != {"include_storage"} or type(value["include_storage"]) is not bool:
                    return
                try:
                    result = fixture.inspect(value["include_storage"])
                    encoded = json.dumps(result, separators=(",", ":")).encode()
                    if len(encoded) > 16_777_216:
                        raise ValueError("Native inspection exceeds its response budget")
                    self.wfile.write(encoded)
                except (OSError, ValueError, RuntimeError) as error:
                    fixture.inspections.append(
                        {"state": "failed", "failure_type": type(error).__name__}
                    )

        directory = os.open(self.ipc, os.O_RDONLY | os.O_DIRECTORY)
        try:
            self.observer = socketserver.UnixStreamServer(
                f"/proc/self/fd/{directory}/assessment.sock", Observer
            )
        finally:
            os.close(directory)
        self.observer_thread = threading.Thread(target=self.observer.serve_forever, daemon=True)
        self.observer_thread.start()

    def inspect(self, include_storage):
        reference = self.reference
        libraries = {
            label: {"sha256": digest(reference.root / "installed" / relative)}
            for label, (_family, relative) in LIBRARIES.items()
        }
        result = inspect(
            reference,
            load(Path(self.settings["profile"])),
            self.bindings["databases"],
            load(Path(self.bindings["read_worker_settings"])),
            load(Path(self.settings["catalog_queries"])),
            {"server_sha256": libraries["as"]["sha256"], "libraries": libraries},
            java_runner=lambda: reference.engine(["exec", self.broker, "java", "-version"]),
            runtime_workers={"db": reference.prefix + "-db", "java": self.broker},
        )
        if not include_storage:
            result["stores"] = []
        path = self.root / f"fresh-assessment-{len(self.inspections)}.json"
        write_json(path, result)
        self.inspections.append(
            {
                "state": "collected",
                "include_storage": include_storage,
                "path": str(path),
                "sha256": digest(path),
            }
        )
        return result

    def leave(self):
        try:
            super().leave()
        finally:
            if self.observer is not None:
                self.observer.shutdown()
                self.observer.server_close()
                self.observer_thread.join()
                self.observer = self.observer_thread = None
