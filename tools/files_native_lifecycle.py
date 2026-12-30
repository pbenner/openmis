"""Each public file mutation is independently read by Java after writer retirement."""

import json

from files_data import prepare
from files_lifecycle_observations import (
    comparison,
    directory,
    native_tree,
    oracle,
    path,
    preserved,
    relocate,
    rust_tree,
    upload,
)
from forms_fixture import mutation
from governance_http import segment
from native_file_catalog import observe as catalog
from native_fixture import write_json
from native_oracle import encode_chunk


def run(fixture, client, size):
    data = prepare(fixture, client)
    owner = data["owner"]["id"]
    original, replacement = b"A" * size, b"B" * size
    # Initialize the owner's native FILES dataset before unrelated-row checks.
    upload(fixture, client, owner, {"sentinel.bin": b"retained unrelated sibling"})
    before = fixture.preserve()
    initial_history = catalog(fixture.reference, owner)["relationship_history"]
    history_path = "/entities/objects/" + segment(owner) + "/history"
    initial_public_history = client.get(history_path)["items"]
    actions = {}

    def check(label, receipt):
        assert receipt["state"] == "completed"
        native_before = catalog(fixture.reference, owner)["relationship_history"]
        public = client.get(history_path)["items"]
        native_delta = [row for row in native_before if row not in initial_history]
        public_delta = [row for row in public if row not in initial_public_history]
        assert not native_delta and not public_delta
        rust = rust_tree(client, owner)
        fixture.leave()
        native = oracle(fixture)
        try:
            java = native_tree(native, owner)
        finally:
            fixture.reference.rpc("logout", [native.token])
        assert catalog(fixture.reference, owner)["relationship_history"] == native_before
        observed = {
            "operation_id": receipt["id"],
            "operation_state": receipt["state"],
            "readback": comparison(java, rust),
            "native_history_delta": native_delta,
            "openmis_history_delta": public_delta,
            "native_actor": None,
            "openmis_native_actor": None,
            "invented_native_attribution": False,
            "requested_actor": "fixture_admin",
            "attribution_basis": "Native six-field AFS listing has no actor; every public entry has modified.actor_id null",
        }
        actions[label] = observed
        write_json(fixture.root / ("native-lifecycle-" + label + ".json"), observed)
        fixture.enter()
        client.rebind(fixture.ready)
        assert rust_tree(client, owner) == java
        return receipt["result"]["value"]

    folder = check("create_directory", directory(fixture, client, owner, "folder ü"))
    receipt, entries = upload(fixture, client, owner, {"original ü.bin": original})
    source = entries[0]
    check("upload", receipt)
    source = client.get(path(source["id"]))
    check(
        "metadata",
        mutation(
            fixture,
            client,
            "PATCH",
            path(source["id"]),
            {
                "description": "Control annotation ü",
                "metadata": json.dumps({"purpose": "native lifecycle"}),
            },
            source["revision"],
        ),
    )
    source = client.get(path(source["id"]))
    assert source["description"] == "Control annotation ü"
    check("rename", relocate(fixture, client, source, "renamed ü.bin"))
    source = client.get(path(source["id"]))
    assert source["logical_path"] == "/renamed ü.bin"
    check("move", relocate(fixture, client, source, source["name"], folder["id"]))
    source = client.get(path(source["id"]))
    copied = check("copy", relocate(fixture, client, source, "copy.bin", action="copy"))
    assert copied["id"] != source["id"]
    source = client.get(path(source["id"]))
    old = dict(source)
    receipt, replaced = upload(
        fixture, client, owner, {source["name"]: replacement}, replacement=source
    )
    check("replace", receipt)
    source = client.get(path(source["id"]))
    assert source["id"] == old["id"] and source["version"] != old["version"]
    assert len(replaced) == 1 and replaced[0]["id"] == source["id"]
    replacement_observed = {
        "old_id": old["id"],
        "new_id": source["id"],
        "old_version": old["version"],
        "new_version": source["version"],
    }
    check(
        "trash", mutation(fixture, client, "DELETE", path(source["id"]), None, source["revision"])
    )
    source = client.get(path(source["id"]))
    assert source["state"] == "trashed"
    check(
        "restore",
        mutation(
            fixture,
            client,
            "POST",
            path(source["id"]) + "/restore",
            {"destination_parent_id": None, "name": "restored.bin"},
            source["revision"],
        ),
    )
    source = client.get(path(source["id"]))
    assert source["state"] == "active" and source["logical_path"] == "/restored.bin"
    mutation(fixture, client, "DELETE", path(source["id"]), None, source["revision"])
    source = client.get(path(source["id"]))
    check(
        "purge",
        mutation(
            fixture, client, "DELETE", path(source["id"]) + "/trash", None, source["revision"]
        ),
    )
    status, _ = client.request("GET", path(source["id"]))
    assert status == 404
    copy_bytes = actions["copy"]["readback"]["openmis"]
    copy_observed = {
        "source_id": source["id"],
        "target_id": copied["id"],
        "source_sha256": copy_bytes["/folder ü/renamed ü.bin"]["sha256"],
        "target_sha256": copy_bytes["/copy.bin"]["sha256"],
    }
    assert copy_observed["source_sha256"] == copy_observed["target_sha256"]
    roundtrip = {"openmis_to_native": dict(actions["purge"]["readback"], overlapping_writers=False)}
    fixture.leave()
    native = oracle(fixture)
    try:
        edited = b"C" * size
        native.afs("write", {}, encode_chunk(owner, "/copy.bin", 0, size, edited))
        java = native_tree(native, owner)
    finally:
        fixture.reference.rpc("logout", [native.token])
    fixture.enter()
    client.rebind(fixture.ready)
    roundtrip["native_edit_to_openmis"] = dict(
        comparison(java, rust_tree(client, owner)), overlapping_writers=False
    )
    assert client.get(path(copied["id"]))["id"] == copied["id"]
    history = catalog(fixture.reference, owner)["relationship_history"]
    assert history == initial_history
    return {
        "actions": actions,
        "replacement": replacement_observed,
        "copy": copy_observed,
        "roundtrip": roundtrip,
        "history": {
            "preexisting_entries_preserved": True,
            "duplicate_entries": len(history)
            - len({json.dumps(r, sort_keys=True) for r in history}),
        },
        **preserved(fixture, before, {owner}),
    }
