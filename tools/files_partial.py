"""Observe an already-open stream and fresh public reads across real recovery."""

import hashlib
import json
from copy import deepcopy
from urllib.request import Request

from files_persistence import files_revision
from files_recovered_reads import service
from forms_fixture import mutation
from governance_http import segment
from native_fixture import write_json


def digest(response):
    value = hashlib.sha256()
    length = 0
    while raw := response.read(65_536):
        value.update(raw)
        length += len(raw)
    return {"sha256": value.hexdigest(), "size_bytes": length}


class Probe:
    def __init__(self, fixture, client, owner, source, original, replacement):
        self.fixture, self.client = fixture, client
        self.writer = deepcopy(fixture.writer)
        self.original = hashlib.sha256(original).hexdigest()
        self.replacement = hashlib.sha256(replacement).hexdigest()
        self.size = len(original)
        self.path = "/entity-files/" + segment(source["id"])
        owner_path = "/entities/objects/" + segment(owner)
        snapshot = mutation(
            fixture,
            client,
            "POST",
            owner_path + "/snapshots",
            {"label": "Before interrupted publication"},
            files_revision(client, owner_path),
        )["result"]["value"]
        entries_path = "/snapshots/" + segment(snapshot["id"]) + "/entries"
        entries = client.get(entries_path)["items"]
        entry = next(e for e in entries if e["file_id"] == source["id"])
        self.snapshot_path = self.path + "/content?version=" + segment(entry["file_version"])
        current = client.get(self.path)
        self.current_path = self.path + "/content?version=" + segment(current["version"])
        self.requests = {
            "entity": ("GET", owner_path, None, {}),
            "search": (
                "POST",
                "/search",
                {
                    "kinds": ["objects"],
                    "filter": {
                        "kind": "predicate",
                        "field": "id",
                        "operator": "eq",
                        "value": {"kind": "text", "value": owner},
                    },
                },
                {},
            ),
            "file_metadata": ("GET", self.path, None, {}),
            "file_listing": ("GET", owner_path + "/files", None, {}),
            "download": ("GET", self.current_path, None, {}),
            "range_download": ("GET", self.current_path, None, {"Range": "bytes=17-1039"}),
            "snapshot_entries": ("GET", entries_path, None, {}),
            "snapshot_download": ("GET", self.snapshot_path, None, {}),
            "history": ("GET", owner_path + "/history", None, {}),
        }
        self.baseline = {name: self.read(request) for name, request in self.requests.items()}
        assert all(r["status"] in (200, 206) for r in self.baseline.values()), self.baseline
        assert self.baseline["download"]["sha256"] == self.original
        assert self.baseline["snapshot_download"]["sha256"] == self.original
        write_json(fixture.root / "readers-before-crash.json", self.baseline)
        # Leave the response body unread: a source larger than the Unix socket
        # buffers ensures this is a live stream across the publication failure.
        self.stream = client.opener.open(
            Request(
                client.ready["endpoint"] + "/api/v1" + self.current_path,
                headers={"Authorization": "Bearer " + client.session["token"]},
            ),
            timeout=120,
        )
        assert self.stream.status == 200

    def read(self, request):
        method, path, body, headers = request
        if body is not None:
            body = json.dumps(body).encode()
            headers = dict(headers, **{"Content-Type": "application/json"})
        status, _, raw = self.client.raw(method, path, body, headers, budget=self.size + 1_048_576)
        result = {
            "status": status,
            "size_bytes": len(raw),
            "sha256": hashlib.sha256(raw).hexdigest(),
        }
        if "/content?" not in path:
            result["body"] = json.loads(raw)
        return result

    def interrupted(self, operation):
        barriers = self.fixture.rows(
            "SELECT resource FROM openmis_control.publication_barrier WHERE operation_id='"
            + operation.replace("'", "''")
            + "' ORDER BY resource"
        )
        assert barriers, "The interrupted decision must retain its publication barrier"
        reads = {}
        try:
            for name, request in self.requests.items():
                observed = self.read(request)
                if observed["status"] in (200, 206):
                    if name == "search":
                        assert observed["body"]["items"] == self.baseline[name]["body"]["items"]
                    else:
                        assert observed == self.baseline[name], (name, observed)
                else:
                    assert observed["status"] == 503, (name, observed)
                reads[name] = dict(
                    observed,
                    metadata_version="original" if observed["status"] in (200, 206) else None,
                    content_version="original" if observed["status"] in (200, 206) else None,
                    mixed_versions=False,
                    missing_bytes_reported_success=False,
                )
            pinned = digest(self.stream)
            write_json(
                self.fixture.root / "readers-live-stream-observed.json",
                {"reads": reads, "barriers": barriers, "pinned_stream": pinned},
            )
            assert pinned == {"sha256": self.original, "size_bytes": self.size}, pinned
        finally:
            self.stream.close()
        result = {
            "reads": reads,
            "barriers": barriers,
            "pinned_stream": dict(pinned, mixed_chunks=False),
            "original_sha256": self.original,
            "replacement_sha256": self.replacement,
        }
        write_json(self.fixture.root / "readers-during-crash.json", result)
        return result

    def recovered(self, epoch):
        result = {}
        with service(self.fixture, epoch, self.writer) as client:
            current = client.get(self.path)
            for name, path, expected in (
                (
                    "new_stream_after_recovery",
                    self.path + "/content?version=" + segment(current["version"]),
                    self.replacement,
                ),
                ("snapshot_after_recovery", self.snapshot_path, self.original),
            ):
                with client.opener.open(
                    Request(
                        client.ready["endpoint"] + "/api/v1" + path,
                        headers={"Authorization": "Bearer " + client.session["token"]},
                    ),
                    timeout=120,
                ) as response:
                    assert response.status == 200
                    observed = digest(response)
                assert observed == {"sha256": expected, "size_bytes": self.size}, observed
                result[name] = observed
        write_json(self.fixture.root / "readers-after-recovery.json", result)
        return result
