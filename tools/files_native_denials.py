"""Failed public file operations preserve native rows, history and committed bytes."""

import json
from pathlib import Path

from files_data import prepare, specimen
from files_guidance_setup import fault
from files_http import FileClient
from files_lifecycle_observations import directory, path, preserved, upload
from forms_fixture import mutation
from native_file_catalog import observe as catalog
from native_fixture import digest, write_json


def run(fixture, client, size):
    data = prepare(fixture, client)
    owner = data["owner"]["id"]
    _, entries = upload(
        fixture, client, owner, {"protected ü.bin": b"A" * size, "conflict.bin": b"conflict"}
    )
    source = next(e for e in entries if e["name"] == "protected ü.bin")
    old_revision = source["revision"]
    mutation(
        fixture,
        client,
        "PATCH",
        path(source["id"]),
        {"description": "Changed revision"},
        old_revision,
    )
    source = client.get(path(source["id"]))
    assert source["revision"] != old_revision
    folder = directory(fixture, client, owner, "parent")["result"]["value"]
    child = directory(fixture, client, owner, "child", folder["id"])["result"]["value"]
    other_space = mutation(
        fixture, client, "POST", "/entities/spaces", {"code": f"DENIAL_{fixture.writer['epoch']}"}
    )["result"]["value"]
    hidden = mutation(
        fixture, client, "POST", "/entities/objects", specimen(data, other_space["id"])
    )["result"]["value"]
    upload(fixture, client, hidden["id"], {"hidden.bin": b"private"})
    baseline = fixture.preserve()
    observer = FileClient(fixture.ready, "fixture_observer")
    denied = {}

    def attempt(label, selected, method, url, payload=None, revision=None, *, obstruction=None):
        before = fixture.preserve()
        if obstruction:
            obstruction(True)
        try:
            transport_status, result = selected.request(method, url, payload, revision)
            receipt = None
            if transport_status == 202:
                assert result["state"] == "queued"
                fixture.dispatch(result["id"])
                receipt = selected.get("/operations/" + result["id"])
                assert receipt["state"] in {"failed", "rejected"}, receipt
                problem = receipt["error"]
            else:
                problem = result
            assert problem["status"] >= 400, (transport_status, result, receipt)
            encoded = json.dumps(problem)
            assert (
                owner not in encoded and hidden["id"] not in encoded and source["id"] not in encoded
            )
        finally:
            if obstruction:
                obstruction(False)
        after = fixture.preserve()
        assert before == after, label
        observed = {
            "status": problem["status"],
            "transport_status": transport_status,
            "problem": problem,
            "receipt": receipt,
            "native_before": before,
            "native_after": after,
            "successful_history_entries": 0,
            "hidden_identity_disclosed": False,
        }
        if obstruction:
            observed["fault_scope"] = (
                "Symlink inserted only during request and removed before independent full-state comparison; external target checked unchanged"
            )
        denied[label] = observed
        write_json(fixture.root / ("native-denial-" + label + ".json"), observed)

    def move(entry, destination_owner=None, parent=None, name="moved.bin"):
        return {
            "destination_owner": destination_owner or entry["owner"],
            "destination_parent_id": parent,
            "name": name,
        }

    attempt(
        "observer_write",
        observer,
        "PATCH",
        path(source["id"]),
        {"description": "forbidden"},
        source["revision"],
    )
    attempt(
        "hidden_owner",
        observer,
        "POST",
        "/entity-files/directories",
        {"owner": {"kind": "objects", "id": hidden["id"]}, "parent_id": None, "name": "forbidden"},
    )
    fixture.permission_fault()
    try:
        attempt(
            "revoked_access",
            client,
            "PATCH",
            path(source["id"]),
            {"description": "forbidden"},
            source["revision"],
        )
    finally:
        fixture.permission_fault(restore=True)
    access = {"kind": "workspace_access", "writable_space": data["forms"]["space"]["id"]}
    fault(fixture, access)
    try:
        attempt(
            "cross_owner_move",
            client,
            "POST",
            path(source["id"]) + "/move",
            move(source, {"kind": "objects", "id": hidden["id"]}),
            source["revision"],
        )
    finally:
        fault(fixture, access, restore=True)
    attempt(
        "stale_revision",
        client,
        "PATCH",
        path(source["id"]),
        {"description": "stale"},
        old_revision,
    )
    folder = client.get(path(folder["id"]))
    attempt(
        "directory_cycle",
        client,
        "POST",
        path(folder["id"]) + "/move",
        move(folder, parent=child["id"], name="cycle"),
        folder["revision"],
    )
    source = client.get(path(source["id"]))
    attempt(
        "path_escape",
        client,
        "POST",
        path(source["id"]) + "/move",
        move(source, name="../escape"),
        source["revision"],
    )
    attempt(
        "conflicting_name",
        client,
        "POST",
        path(source["id"]) + "/move",
        move(source, name="conflict.bin"),
        source["revision"],
    )
    attempt(
        "unsupported_version_purge",
        client,
        "DELETE",
        path(source["id"]) + "/trash?version=" + source["version"],
        revision=source["revision"],
    )

    physical = catalog(fixture.reference, owner)["physical"]
    assert len(physical) == 1
    settings = fixture.storage_settings
    stores = [
        s
        for s in settings["stores"]
        if s["code"] == settings["afs_datastore"] and s["share"] == physical[0]["share_id"]
    ]
    assert len(stores) == 1
    committed = Path(settings["committed_root"])
    tree = committed / stores[0]["relative_prefix"] / physical[0]["location"]
    assert tree.is_relative_to(committed) and tree.is_dir() and not tree.is_symlink()
    external = fixture.root / "external-symlink-target"
    external.mkdir()
    sentinel = external / "retained.bin"
    sentinel.write_bytes(b"outside native storage")
    sentinel_sha = digest(sentinel)
    link = tree / "escape-link"
    original_directory_times = tree.stat()
    link_identity = None

    def symlink(enabled):
        nonlocal link_identity
        if enabled:
            assert not link.exists() and not link.is_symlink()
            link.symlink_to(external, target_is_directory=True)
            link_identity = link.lstat().st_ino
        else:
            assert (
                link.is_symlink()
                and link.lstat().st_ino == link_identity
                and link.readlink() == external
            )
            link.unlink()
            # Preserve the enclosing directory's pre-injection metadata exactly.
            import os

            os.utime(
                tree,
                ns=(original_directory_times.st_atime_ns, original_directory_times.st_mtime_ns),
            )
            assert digest(sentinel) == sentinel_sha

    attempt(
        "symlink_escape",
        client,
        "PATCH",
        path(source["id"]),
        {"description": "must-not-follow"},
        source["revision"],
        obstruction=symlink,
    )
    fixture.client_observations = observer.observations
    return {"denied": denied, **preserved(fixture, baseline, {owner, hidden["id"]})}
