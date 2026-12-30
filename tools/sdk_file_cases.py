"""Complete typed SDK file operations, with bounded byte comparisons."""

from files_crash import sha, stage
from files_lifecycle_observations import directory, path, relocate, rust_tree, upload
from files_persistence import files_revision
from forms_fixture import mutation
from governance_http import segment
from sdk_record_cases import ready_page


def run(fixture, client, data):
    owner = data["owner"]["id"]
    owner_path = "/entities/objects/" + segment(owner)
    payload = bytes(range(251)) * 33 + b"\x00\xff"
    _, entries = upload(fixture, client, owner, {"native ü.bin": payload, "empty.txt": b""})
    source = next(item for item in entries if item["name"] == "native ü.bin")
    status, _, raw = client.raw(
        "GET",
        path(source["id"]) + "/content?version=" + segment(source["version"]),
        headers={"Range": "bytes=17-103"},
    )
    assert status == 206 and raw == payload[17:104]
    folder = directory(fixture, client, owner, "SDK folder ü")["result"]["value"]
    source = mutation(
        fixture,
        client,
        "PATCH",
        path(source["id"]),
        {"description": "Typed SDK annotation", "metadata": '{"empty":"","null":null}'},
        source["revision"],
    )["result"]["value"]
    source = relocate(fixture, client, source, "moved ü.bin", folder["id"])["result"]["value"]
    copied = relocate(fixture, client, source, "copy.bin", action="copy")["result"]["value"]
    snapshot = mutation(
        fixture,
        client,
        "POST",
        owner_path + "/snapshots",
        {"label": "SDK pinned bytes"},
        files_revision(client, owner_path),
    )["result"]["value"]
    spath = "/snapshots/" + segment(snapshot["id"])
    assert client.get(spath) == snapshot
    assert any(s["id"] == snapshot["id"] for s in client.get(owner_path + "/snapshots")["items"])
    snapshots = client.get(spath + "/entries")["items"]
    assert snapshots
    for entry in snapshots:
        status, _, raw = client.raw(
            "GET", path(entry["file_id"]) + "/content?version=" + segment(entry["file_version"])
        )
        assert status == 200 and raw in (payload, b"")
    mutation(fixture, client, "DELETE", spath, None, snapshot["revision"])
    mutation(fixture, client, "DELETE", path(copied["id"]), None, copied["revision"])
    copied = client.get(path(copied["id"]))
    copied = mutation(
        fixture,
        client,
        "POST",
        path(copied["id"]) + "/restore",
        {"destination_parent_id": None, "name": "restored.bin"},
        copied["revision"],
    )["result"]["value"]
    mutation(fixture, client, "DELETE", path(copied["id"]), None, copied["revision"])
    copied = client.get(path(copied["id"]))
    mutation(fixture, client, "DELETE", path(copied["id"]) + "/trash", None, copied["revision"])
    transfer, checksums = stage(
        client, data["target"], {"dataset ü.bin": payload, "empty.txt": b""}
    )
    assert client.get("/transfers/" + segment(transfer["id"]) + "/chunks")["items"]
    client.finalize(fixture, transfer, checksums)
    final = client.get("/transfers/" + segment(transfer["id"]))
    dataset = next(v for v in final["published_resources"] if v["kind"] == "dataset")
    dataset_path = "/datasets/" + segment(dataset["id"]) + "/files"
    files = client.get(dataset_path)["items"]
    observed = {}
    for entry in files:
        if entry.get("directory", False):
            continue
        status, _, raw = client.raw("GET", dataset_path + "/" + segment(entry["id"]) + "/content")
        assert status == 200 and raw in (payload, b"")
        observed[entry["logical_path"]] = sha(raw)
        if raw:
            status, _, partial = client.raw(
                "GET",
                dataset_path + "/" + segment(entry["id"]) + "/content",
                headers={"Range": "bytes=17-103"},
            )
            assert status == 206 and partial == raw[17:104]
    assert len(observed) == 2
    pending, _ = stage(
        client,
        {"kind": "entity_files", "owner": {"kind": "objects", "id": owner}, "parent_id": None},
        {"cancelled.bin": b""},
    )
    status, receipt = client.request(
        "DELETE", "/transfers/" + segment(pending["id"]), revision=pending["revision"]
    )
    assert status == 202 and receipt["state"] == "completed"
    assert client.get("/transfers/" + segment(pending["id"]))["state"] == "cancelled"
    ready_page(client, "/entities/objects?limit=1")
    search_status, found = client.request(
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
            "limit": 2,
        },
    )
    assert search_status == 200 and any(item["id"] == owner for item in found["items"])
    return {
        "owner": owner,
        "afs_tree": rust_tree(client, owner),
        "dataset": dataset["id"],
        "dataset_sha256": observed,
        "snapshot": snapshot["id"],
        "range_sha256": sha(payload[17:104]),
    }
