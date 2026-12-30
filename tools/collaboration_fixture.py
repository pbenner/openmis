"""Public native collaboration uses the declared committed root and physical fences."""

import json
from contextlib import contextmanager
from pathlib import Path

from compatibility_fixture import private
from compatibility_preservation import snapshot
from compatibility_scenarios import load
from files_fixture import FilesFixture


class CollaborationFixture(FilesFixture):
    @contextmanager
    def replica(self):
        original_process, original_ready = self.process, self.ready
        self.process, self.ready = None, None
        try:
            self.start()
            yield self.ready
        finally:
            self.stop()
            self.process, self.ready = original_process, original_ready

    def probe(self, probe):
        number = len(list(self.ipc.glob("collaboration-probe-*.json")))
        config = self.ipc / f"collaboration-probe-{number}.json"
        private(
            config,
            json.dumps(
                {
                    "format": "openmis.governance-worker/1",
                    "fixture_only": True,
                    "core": self.broker_core,
                    "action": {"kind": "collaboration_probe", "probe": probe},
                }
            )
            + "\n",
        )
        result = self.reference.engine(
            [
                "exec",
                self.broker,
                self.writer["worker"],
                "governance-worker",
                "--settings",
                "/ipc/" + config.name,
            ]
        )
        return json.loads(result.stdout)

    def prune_operation_results(self):
        return self.probe("prune_results")

    def preserve(self):
        bindings = load(Path(self.bindings["read_worker_settings"]))
        return snapshot(
            self.reference,
            load(Path(self.settings["catalog_queries"])),
            role="fixture_reader",
            socket=self.reference.mount + "/socket",
            root=Path(bindings["storage"]["committed_root"]),
            max_total_file_bytes=self.preservation_budget,
        )
