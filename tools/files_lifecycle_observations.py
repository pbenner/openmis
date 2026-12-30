"""Independent Java AFS and public Rust observations of one isolated native owner."""

import hashlib
from datetime import datetime
from pathlib import Path
from urllib.parse import urlencode

from files_crash import sha, stage
from forms_fixture import mutation
from forms_preservation import OPERATIONAL
from governance_http import segment
from native_file_observations import parse_listing
from native_fixture import write_json
from native_oracle import NativeOracle, decode_chunk, encode_chunk


def path(identity):
    return "/entity-files/" + segment(identity)


def upload(fixture, client, owner, contents, *, parent=None, replacement=None):
    target = (
        {
            "kind": "entity_file_replacement",
            "file_id": replacement["id"],
            "expected_revision": replacement["revision"],
        }
        if replacement
        else {
            "kind": "entity_files",
            "owner": {"kind": "objects", "id": owner},
            "parent_id": parent,
        }
    )
    transfer, checksums = stage(client, target, contents)
    receipt = client.finalize(fixture, transfer, checksums)
    final = client.get("/transfers/" + segment(transfer["id"]))
    return receipt, [client.get(path(r["id"])) for r in final["published_resources"]]


def directory(fixture, client, owner, name, parent=None):
    return mutation(
        fixture,
        client,
        "POST",
        "/entity-files/directories",
        {"owner": {"kind": "objects", "id": owner}, "parent_id": parent, "name": name},
    )


def relocate(fixture, client, entry, name, parent=None, *, action="move"):
    return mutation(
        fixture,
        client,
        "POST",
        path(entry["id"]) + "/" + action,
        {"destination_owner": entry["owner"], "destination_parent_id": parent, "name": name},
        entry["revision"],
    )


def rust_tree(client, owner):
    result, pending = {}, [(None, False), (None, True)]
    while pending:
        parent, trashed = pending.pop()
        cursor = None
        while True:
            query = {"limit": 200, "state": "trashed" if trashed else "active"}
            if parent is not None:
                query["parent_id"] = parent
            if cursor is not None:
                query["cursor"] = cursor
            page = client.get("/entities/objects/" + segment(owner) + "/files?" + urlencode(query))
            for entry in page["items"]:
                name = entry["logical_path"]
                assert name not in result and len(result) < 256
                modified = entry["modified"]
                assert modified["actor_id"] is None
                observation = {
                    "directory": entry["kind"] == "directory",
                    "size": int(entry["size_bytes"]) if "size_bytes" in entry else None,
                    "modified_epoch_ms": round(
                        datetime.fromisoformat(modified["at"]).timestamp() * 1000
                    ),
                    "actor": modified["actor_id"],
                }
                if observation["directory"]:
                    pending.append((entry["id"], trashed))
                else:
                    status, _, raw = client.raw(
                        "GET", path(entry["id"]) + "/content?version=" + segment(entry["version"])
                    )
                    assert status == 200 and len(raw) == observation["size"]
                    observation["sha256"] = sha(raw)
                result[name] = observation
            cursor = page["page"]["next_cursor"]
            if cursor is None:
                break
    return result


def oracle(fixture):
    value = NativeOracle(fixture.reference, {"namespace": "OM_FILES"}, client_directory="client")
    value.token = fixture.reference.login()
    return value


def native_tree(native, owner):
    _, raw = native.afs("list", {"owner": owner, "source": "/", "recursively": True})
    rows = parse_listing(raw)
    result = {}
    for row in rows:
        parts = row["path"].split("/")
        if ".afs" in parts or ".afs.snapshots" in parts or row["path"] == "/.afs.trash":
            continue
        entry = {k: row[k] for k in ("directory", "size", "modified_epoch_ms")}
        # The six-field native listing has no actor field.
        entry["actor"] = None
        if not row["directory"]:
            assert 0 <= row["size"] <= 8_388_608
            _, body = native.afs("read", {}, encode_chunk(owner, row["path"], 0, row["size"], b""))
            raw = decode_chunk(body)["data"]
            assert len(raw) == row["size"]
            entry["sha256"] = hashlib.sha256(raw).hexdigest()
        result[row["path"]] = entry
    return result


def comparison(native, rust):
    assert native and native == rust, (native, rust)
    return {
        "native_origin": "native-as-dss-afs",
        "openmis_origin": "rust-adapter",
        "native": native,
        "openmis": rust,
    }


def preserved(fixture, before, owners):
    after = fixture.preserve()
    write_json(fixture.root / "file-preservation-before.json", before)
    write_json(fixture.root / "file-preservation-after.json", after)
    committed = Path(fixture.storage_settings["committed_root"])
    relative = committed.relative_to(fixture.reference.root / "content").as_posix()
    prefix = "" if relative == "." else relative + "/"
    owned = []
    if owners:
        codes = ",".join("'" + owner.replace("'", "''") + "'" for owner in sorted(owners))
        locations = fixture.reference.rows(
            "openbis_prod",
            "SELECT d.code,e.location,e.share_id,s.code AS store FROM data_all d "
            "JOIN external_data e ON e.id=d.id JOIN data_stores s ON s.id=d.dast_id "
            "WHERE d.afs_data AND d.code IN (" + codes + ")",
        )
        assert {r["code"] for r in locations} == owners
        for row in locations:
            stores = [
                s
                for s in fixture.storage_settings["stores"]
                if s["code"] == row["store"] and s["share"] == row["share_id"]
            ]
            assert len(stores) == 1
            native = committed / stores[0]["relative_prefix"] / row["location"]
            assert native.is_relative_to(committed) and ".." not in native.parts
            owned.append(native.relative_to(fixture.reference.root / "content").as_posix() + "/")

    def select(snapshot):
        records = {
            k: v
            for k, v in snapshot["research_content"]["openbis_prod"].items()
            if k not in OPERATIONAL
        }
        files = {
            p: v
            for p, v in snapshot["files"].items()
            if p.startswith(prefix) and not any(p.startswith(root) for root in owned)
        }
        return {
            "unrelated_records": records,
            "unrelated_history": snapshot["history"],
            "unrelated_files": files,
            "native_storage_references": {k: records[k] for k in ("data_all", "external_data")},
        }

    selected_before, selected_after = select(before), select(after)
    write_json(
        fixture.root / "file-preservation-selected.json",
        {"before": selected_before, "after": selected_after},
    )
    assert selected_before == selected_after
    unresolved = fixture.rows(
        "SELECT operation_id,resource,state FROM openmis_control.participant WHERE state NOT IN ('committed','aborted') ORDER BY operation_id,resource"
    )
    assert not unresolved
    return {
        "before": selected_before,
        "after": selected_after,
        "unresolved_participants": unresolved,
        "preservation_scope": "Complete native rows/history and storage references; unrelated files under the explicitly configured committed root. Private staging and fencing probes are retained in the full snapshots but are not native research files.",
    }


def preservation_probe(fixture, client, size):
    """Diagnostic handover only; this does not qualify the lifecycle contract."""
    from files_data import prepare

    data = prepare(fixture, client)
    owner = data["owner"]["id"]
    upload(fixture, client, owner, {"preservation-probe.bin": b"A" * size})
    before = fixture.preserve()
    write_json(fixture.root / "file-preservation-before.json", before)
    fixture.leave()
    native = oracle(fixture)
    try:
        native_tree(native, owner)
    finally:
        fixture.reference.rpc("logout", [native.token])
    fixture.enter()
    client.rebind(fixture.ready)
    return {"scope": "diagnostic-native-file-preservation", **preserved(fixture, before, {owner})}
