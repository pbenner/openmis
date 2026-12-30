"""Pinned native versions survive public mutations and exclusive Java handovers."""

from files_crash import sha
from files_data import prepare
from files_lifecycle_observations import (
    comparison,
    directory,
    oracle,
    path,
    preserved,
    relocate,
    upload,
)
from files_persistence import files_revision
from forms_fixture import mutation
from governance_http import segment
from native_file_observations import parse_listing
from native_fixture import write_json
from native_oracle import decode_chunk, encode_chunk


def run(fixture, client, size):
    data = prepare(fixture, client)
    owner = data["owner"]["id"]
    owner_path = "/entities/objects/" + segment(owner)
    original, edited = b"A" * size, b"B" * size
    _, files = upload(
        fixture,
        client,
        owner,
        {"snapshot ü.bin": original, "independent.bin": b"independent original"},
    )
    source = next(e for e in files if e["name"] == "snapshot ü.bin")
    folder = directory(fixture, client, owner, "destination ü")["result"]["value"]
    before = fixture.preserve()
    snapshot = mutation(
        fixture,
        client,
        "POST",
        owner_path + "/snapshots",
        {"label": "Original experiment ü"},
        files_revision(client, owner_path),
    )["result"]["value"]
    spath = "/snapshots/" + segment(snapshot["id"])
    entries = client.get(spath + "/entries")["items"]
    expected, initial = {}, []
    for entry in entries:
        status, _, raw = client.raw(
            "GET", path(entry["file_id"]) + "/content?version=" + segment(entry["file_version"])
        )
        assert status == 200
        expected[entry["file_id"]] = {"size": len(raw), "sha256": sha(raw)}
        initial.append(dict(entry, version=entry["file_version"], sha256=sha(raw)))
    assert len(entries) == 2
    snapshots, native_names = {}, {}

    def pinned():
        assert client.get(spath) == snapshot
        assert client.get(spath + "/entries")["items"] == entries
        observed = {}
        for entry in entries:
            status, _, raw = client.raw(
                "GET", path(entry["file_id"]) + "/content?version=" + segment(entry["file_version"])
            )
            assert status == 200
            observed[entry["file_id"]] = {"size": len(raw), "sha256": sha(raw)}
        assert observed == expected
        return observed

    def native_pinned(native, *, capture=False):
        _, listing = native.afs("list", {"owner": owner, "source": "/", "recursively": True})
        rows = [
            r
            for r in parse_listing(listing)
            if not r["directory"] and "/.afs.snapshots/" in r["path"]
        ]
        result = {}
        for entry in entries:
            if capture:
                # The first native view follows exactly one group capture.
                candidates = [
                    r
                    for r in rows
                    if "/.afs.snapshots/" + entry["logical_path"].rsplit("/", 1)[1] + "/"
                    in r["path"]
                ]
                assert len(candidates) == 1, candidates
                native_names[entry["file_id"]] = candidates[0]["path"].rsplit("/", 1)[1]
            current = client_entries[entry["file_id"]]
            parent, name = current["logical_path"].rsplit("/", 1)
            selected = parent + "/.afs.snapshots/" + name + "/" + native_names[entry["file_id"]]
            candidates = [r for r in rows if r["path"] == selected]
            assert len(candidates) == 1
            row = candidates[0]
            _, body = native.afs("read", {}, encode_chunk(owner, selected, 0, row["size"], b""))
            raw = decode_chunk(body)["data"]
            result[entry["file_id"]] = {"size": len(raw), "sha256": sha(raw)}
        assert result == expected
        return result

    client_entries = {}

    def check(label, *, capture=False, native_edit=False):
        rust = pinned()
        client_entries.update({e["file_id"]: client.get(path(e["file_id"])) for e in entries})
        fixture.leave()
        native = oracle(fixture)
        try:
            if native_edit:
                current = client_entries[source["id"]]
                native.afs(
                    "write", {}, encode_chunk(owner, current["logical_path"], 0, size, b"C" * size)
                )
            java = native_pinned(native, capture=capture)
        finally:
            fixture.reference.rpc("logout", [native.token])
        observed = dict(comparison(java, rust), entries=initial, all_pinned_bytes_equal=True)
        write_json(fixture.root / ("native-snapshot-" + label + ".json"), observed)
        fixture.enter()
        client.rebind(fixture.ready)
        assert pinned() == java
        if not capture:
            snapshots[label] = observed

    check("initial", capture=True)
    source = client.get(path(source["id"]))
    upload(fixture, client, owner, {source["name"]: edited}, replacement=source)
    check("replaced")
    source = client.get(path(source["id"]))
    relocate(fixture, client, source, "moved ü.bin", folder["id"])
    check("renamed_and_moved")
    source = client.get(path(source["id"]))
    mutation(fixture, client, "DELETE", path(source["id"]), None, source["revision"])
    check("trashed")
    source = client.get(path(source["id"]))
    status, rejected = client.request(
        "DELETE",
        path(source["id"]) + "/trash?version=" + segment(entries[0]["file_version"]),
        revision=source["revision"],
    )
    assert 400 <= status < 500, (status, rejected)
    unsupported_status = status
    check("unsupported_version_purge_attempted")
    source = client.get(path(source["id"]))
    mutation(fixture, client, "POST", path(source["id"]) + "/restore", {}, source["revision"])
    check("native_return")
    check("native_edit_return", native_edit=True)
    second = mutation(
        fixture,
        client,
        "POST",
        owner_path + "/snapshots",
        {"label": "Independent later group"},
        files_revision(client, owner_path),
    )["result"]["value"]
    second_path = "/snapshots/" + segment(second["id"])
    second_entries = client.get(second_path + "/entries")["items"]
    second_before = {}
    for entry in second_entries:
        status, _, raw = client.raw(
            "GET", path(entry["file_id"]) + "/content?version=" + segment(entry["file_version"])
        )
        assert status == 200
        second_before[entry["file_id"]] = sha(raw)
    retired = mutation(fixture, client, "DELETE", spath, None, snapshot["revision"])
    assert retired["result"]["value"]["purged"] is False
    status, _ = client.request("GET", spath)
    assert status == 404
    for entry in second_entries:
        code, _, raw = client.raw(
            "GET", path(entry["file_id"]) + "/content?version=" + segment(entry["file_version"])
        )
        assert code == 200 and sha(raw) == second_before[entry["file_id"]]
    source = client.get(path(source["id"]))
    mutation(fixture, client, "DELETE", path(source["id"]), None, source["revision"])
    source = client.get(path(source["id"]))
    purged = mutation(
        fixture, client, "DELETE", path(source["id"]) + "/trash", None, source["revision"]
    )
    pinned_entry = next(e for e in second_entries if e["file_id"] == source["id"])
    missing, _, raw = client.raw(
        "GET", path(source["id"]) + "/content?version=" + segment(pinned_entry["file_version"])
    )
    assert missing >= 400 and raw != b"C" * size
    assert client.get(second_path) == second
    assert client.get(second_path + "/entries")["items"] == second_entries
    return {
        "snapshot": {
            "initial_entries": initial,
            "label_preserved": True,
            "native_attribution_preserved": True,
            "attribution_scope": "OpenMIS-only group attribution and absent per-file native actors",
        },
        "snapshots": snapshots,
        "unsupported_version_purge": {"status": unsupported_status, "response": rejected},
        "snapshot_delete": {
            "operation_state": retired["state"],
            "subsequent_read_status": status,
            "other_snapshot_bytes_preserved": True,
        },
        "whole_file_purge": {
            "operation_state": purged["state"],
            "pinned_download_status": missing,
            "snapshot_manifest_preserved": True,
            "current_bytes_substituted": False,
        },
        **preserved(fixture, before, {owner}),
    }
