"""Native dataset availability fixtures, with retained and reversible missing bytes.

This exercises reading archived metadata, not operation of an archive backend.
Only newly registered files are moved, with their inode, digest and parent times
checked when restored. Existing native datasets are never changed.
"""

import os
from pathlib import Path
from urllib.parse import quote

from compatibility_comparison import Graph
from files_crash import stage
from files_lifecycle_observations import oracle
from governance_http import segment
from native_fixture import digest, write_json
from native_lifecycle_physical import datastore_base
from native_oracle import dto


def native_download_outcome(status, body):
    # Native DSS serves its unavailable-resource HTML with HTTP 200. Preserve
    # that transport fact; it is not a successful file-content response.
    if status >= 400:
        return False
    assert status == 200, ("Unexpected native download transport", status)
    return not (
        body.startswith(b"<html><body><h1>Error</h1>\n")
        and body.rstrip().endswith(b"</body></html>")
    )


def dataset_path(identity):
    return "/datasets/" + segment(identity)


def register(fixture, client, data, name, content):
    transfer, checksums = stage(client, data["target"], {name: content})
    client.finalize(fixture, transfer, checksums)
    resources = client.get("/transfers/" + segment(transfer["id"]))["published_resources"]
    assert len(resources) == 1 and resources[0]["kind"] == "dataset", resources
    identity = resources[0]["id"]
    page = client.get(dataset_path(identity) + "/files?limit=200")
    files = [entry for entry in page["items"] if not entry["directory"]]
    assert len(files) == 1
    entry = files[0]
    status, _, raw = client.raw(
        "GET", dataset_path(identity) + "/files/" + segment(entry["id"]) + "/content"
    )
    assert status == 200 and raw == content
    return {"id": identity, "file": entry}


def native_metadata(native, identity):
    reply = native.request(
        "getDataSets",
        [
            native.token,
            [dto("dataset.id.DataSetPermId", permId=identity)],
            dto(
                "dataset.fetchoptions.DataSetFetchOptions",
                physicalData=dto("dataset.fetchoptions.PhysicalDataFetchOptions"),
                linkedData=dto("dataset.fetchoptions.LinkedDataFetchOptions"),
            ),
        ],
    )
    graph = Graph(reply)
    record = graph.object(reply[identity])
    physical = graph.object(record["physicalData"]) if record.get("physicalData") else None
    return {"kind": record["kind"], "status": physical["status"] if physical else None}


class DatasetStates:
    def __init__(self, fixture, client, data):
        self.fixture, self.client = fixture, client
        self.retained = []
        self.datasets = {
            label: register(
                fixture, client, data, label + " ü.bin", label.encode() + b" native bytes"
            )
            for label in ("physical_dss", "missing_bytes", "archived_bytes")
        }
        # These preexisting synthetic records are read only throughout this case.
        for label, kind in (("linked_dataset", "LINK"), ("container_dataset", "CONTAINER")):
            rows = fixture.reference.rows(
                "openbis_prod",
                "SELECT code FROM data_all WHERE data_set_kind='"
                + kind
                + "' AND del_id IS NULL ORDER BY id LIMIT 1",
            )
            assert len(rows) == 1
            self.datasets[label] = {"id": rows[0]["code"]}

    def remove_bytes(self, label):
        fixture = self.fixture
        dataset = self.datasets[label]
        rows = fixture.reference.rows(
            "openbis_prod",
            "SELECT e.location,e.share_id,s.code AS store FROM external_data e JOIN data_all d ON d.id=e.id "
            "JOIN data_stores s ON s.id=d.dast_id WHERE d.code='"
            + dataset["id"].replace("'", "''")
            + "'",
        )
        assert len(rows) == 1
        row = rows[0]
        stores = [
            s
            for s in fixture.storage_settings["stores"]
            if s["code"] == row["store"] and s["share"] == row["share_id"]
        ]
        assert len(stores) == 1
        root = Path(fixture.storage_settings["committed_root"])
        file = (
            root / stores[0]["relative_prefix"] / row["location"] / dataset["file"]["logical_path"]
        )
        assert (
            file.is_relative_to(root)
            and ".." not in file.parts
            and file.is_file()
            and not file.is_symlink()
        )
        retained = fixture.root / (label + "-retained-bytes")
        assert not retained.exists()
        stat, parent_stat, sha = file.stat(), file.parent.stat(), digest(file)
        file.rename(retained)
        self.retained.append((file, retained, stat.st_ino, sha, parent_stat))

    def prepare(self):
        fixture = self.fixture
        fixture.leave()
        native = oracle(fixture)
        try:
            archived = self.datasets["archived_bytes"]["id"]
            native.request(
                "updateDataSets",
                [
                    native.token,
                    [
                        dto(
                            "dataset.update.DataSetUpdate",
                            dataSetId=dto("dataset.id.DataSetPermId", permId=archived),
                            physicalData=dto(
                                "common.update.FieldUpdateValue",
                                isModified=True,
                                value=dto(
                                    "dataset.update.PhysicalDataUpdate",
                                    status=dto(
                                        "common.update.FieldUpdateValue",
                                        value="ARCHIVED",
                                        isModified=True,
                                    ),
                                ),
                            ),
                        )
                    ],
                ],
            )
            assert native_metadata(native, archived)["status"] == "ARCHIVED"
            self.remove_bytes("missing_bytes")
            self.remove_bytes("archived_bytes")
            self.native = {}
            for label, dataset in self.datasets.items():
                metadata = native_metadata(native, dataset["id"])
                stores = fixture.reference.rows(
                    "openbis_prod",
                    "SELECT s.code FROM data_stores s JOIN data_all d ON s.id=d.dast_id WHERE d.code='"
                    + dataset["id"].replace("'", "''")
                    + "'",
                )
                assert len(stores) == 1
                base = datastore_base(fixture.reference, stores[0]["code"])
                file = dataset.get("file", {"logical_path": "unavailable.bin"})
                status, raw = native.http(
                    "GET",
                    base
                    + quote(dataset["id"], safe="")
                    + "/"
                    + quote(file["logical_path"], safe=""),
                    {"sessionID": native.token},
                )
                self.native[label] = {
                    "metadata": metadata,
                    "download_status": status,
                    "download_bytes": len(raw),
                    "download_success": native_download_outcome(status, raw),
                }
                if label == "physical_dss":
                    from files_crash import sha

                    assert self.native[label]["download_success"]
                    self.native[label]["sha256"] = sha(raw)
                else:
                    if not self.native[label]["download_success"]:
                        self.native[label]["error_response"] = fixture.reference.sanitize(
                            raw.decode("utf-8", errors="replace")[:2000]
                        )
                write_json(fixture.root / "native-dataset-states.json", self.native)
                if label != "physical_dss":
                    assert not self.native[label]["download_success"], (label, status)
        finally:
            fixture.reference.rpc("logout", [native.token])
        fixture.enter()
        self.client.rebind(fixture.ready)

    def restore(self):
        for file, retained, inode, sha, parent in reversed(self.retained):
            assert not file.exists() and retained.stat().st_ino == inode and digest(retained) == sha
            retained.rename(file)
            os.utime(file.parent, ns=(parent.st_atime_ns, parent.st_mtime_ns))
        self.retained.clear()

    def observation(self, label):
        dataset = self.datasets[label]
        status, page = self.client.request("GET", dataset_path(dataset["id"]) + "/files?limit=200")
        file_id = dataset.get("file", {"id": "no-local-file"})["id"]
        download_status, _, raw = self.client.raw(
            "GET", dataset_path(dataset["id"]) + "/files/" + segment(file_id) + "/content"
        )
        return {
            "list_status": status,
            "page": page,
            "download_status": download_status,
            "download": raw,
        }
