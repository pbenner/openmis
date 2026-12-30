"""A real Java write between two OpenMIS generations, using one control store."""

from files_crash import sha, stage
from files_data import prepare
from forms_fixture import mutation
from governance_http import segment
from native_fixture import write_json
from native_oracle import NativeOracle, decode_chunk, encode_chunk


def files_revision(client, owner_path):
    client.get(owner_path + "/files")
    headers = {k.lower(): v for k, v in client.last_headers.items()}
    revision = headers["etag"]
    assert revision.startswith('"') and revision.endswith('"')
    return revision[1:-1]


def run(fixture, client, size):
    data = prepare(fixture, client)
    owner = data["owner"]["id"]
    original, edited = b"A" * size, b"B" * size
    transfer, checksums = stage(
        client,
        {
            "kind": "entity_files",
            "owner": {"kind": "objects", "id": owner},
            "parent_id": None,
        },
        {"persistence ü.bin": original},
    )
    client.finalize(fixture, transfer, checksums)
    published = client.get("/transfers/" + segment(transfer["id"]))["published_resources"]
    assert len(published) == 1
    path = "/entity-files/" + segment(published[0]["id"])
    entry = client.get(path)
    description = "OpenMIS-only description survives the native writer"
    mutation(fixture, client, "PATCH", path, {"description": description}, entry["revision"])
    owner_path = "/entities/objects/" + segment(owner)
    revision = files_revision(client, owner_path)
    label = "Before native editing ü"
    snapshot = mutation(
        fixture,
        client,
        "POST",
        owner_path + "/snapshots",
        {"label": label},
        revision,
    )["result"]["value"]
    spath = "/snapshots/" + segment(snapshot["id"])
    entries = client.get(spath + "/entries")["items"]
    assert len(entries) == 1
    pinned_path = path + "/content?version=" + segment(entries[0]["file_version"])
    status, _, raw = client.raw("GET", pinned_path)
    assert status == 200 and raw == original
    control = fixture.control_manifest["control_database"]
    extension_before = fixture.rows(
        "SELECT id,manifest,actor_id,created_at FROM openmis_control.file_snapshot ORDER BY id"
    )
    annotation_before = fixture.rows(
        "SELECT file_id,content,actor_id,modified_at FROM openmis_control.file_annotation_event ORDER BY operation_id"
    )
    write_json(
        fixture.root / "before-native-file-edit.json",
        {"control_database": control, "snapshot": snapshot, "entries": entries},
    )
    fixture.leave()
    oracle = NativeOracle(fixture.reference, {"namespace": "OM_FILES"}, client_directory="client")
    oracle.token = fixture.reference.login()
    try:
        _, body = oracle.afs("read", {}, encode_chunk(owner, "/persistence ü.bin", 0, size, b""))
        assert decode_chunk(body)["data"] == original
        oracle.afs("write", {}, encode_chunk(owner, "/persistence ü.bin", 0, size, edited))
        _, body = oracle.afs("read", {}, encode_chunk(owner, "/persistence ü.bin", 0, size, b""))
        native_sha = sha(decode_chunk(body)["data"])
        assert native_sha == sha(edited)
    finally:
        fixture.reference.rpc("logout", [oracle.token])
    fixture.enter()
    client.rebind(fixture.ready)
    assert fixture.control_manifest["control_database"] == control
    assert (
        fixture.rows(
            "SELECT id,manifest,actor_id,created_at FROM openmis_control.file_snapshot ORDER BY id"
        )
        == extension_before
    )
    assert (
        fixture.rows(
            "SELECT file_id,content,actor_id,modified_at FROM openmis_control.file_annotation_event ORDER BY operation_id"
        )
        == annotation_before
    )
    after = client.get(path)
    assert after["description"] == description
    assert client.get(spath) == snapshot
    assert client.get(spath + "/entries")["items"] == entries
    status, _, raw = client.raw("GET", path + "/content?version=" + segment(after["version"]))
    assert status == 200 and raw == edited
    status, _, pinned = client.raw("GET", pinned_path)
    assert status == 200 and pinned == original
    revision = files_revision(client, owner_path)
    second = mutation(
        fixture,
        client,
        "POST",
        owner_path + "/snapshots",
        {"label": "After native editing"},
        revision,
    )["result"]["value"]
    retired = mutation(fixture, client, "DELETE", spath, None, snapshot["revision"])
    assert retired["result"]["value"]["purged"] is False
    status, _ = client.request("GET", spath)
    assert status == 404
    assert client.get("/snapshots/" + segment(second["id"]))["label"] == second["label"]
    retained = fixture.rows(
        "SELECT id,manifest,actor_id,created_at FROM openmis_control.file_snapshot ORDER BY id"
    )
    assert all(row in retained for row in extension_before), (
        "Snapshot retirement erased audit metadata"
    )
    status, _, retained_bytes = client.raw("GET", pinned_path)
    assert status == 200 and retained_bytes == original
    return {
        "scope": "native-file-control-persistence-smoke",
        "control_database": control,
        "same_control_database": True,
        "description_preserved": True,
        "snapshot_label_preserved": True,
        "snapshot_entries_preserved": True,
        "snapshot_attribution_preserved": True,
        "native_edited_sha256": native_sha,
        "openmis_current_sha256": sha(raw),
        "original_sha256": sha(original),
        "pinned_snapshot_sha256": sha(pinned),
        "snapshot": snapshot,
        "entries": entries,
        "snapshot_retirement": {
            "operation_id": retired["id"],
            "purged": False,
            "subsequent_read_status": 404,
            "audit_retained": True,
            "native_version_sha256": sha(retained_bytes),
        },
    }
