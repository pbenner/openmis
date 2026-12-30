"""Populate real file-metadata targets before persistent record workers start."""

import hashlib

from files_http import FileClient
from governance_http import segment
from native_fixture import write_json


def seed_files(fixture, inventory):
    admin = FileClient(fixture.ready)
    reader = FileClient(fixture.ready, "fixture_observer")
    evidence = []
    for index, owner in enumerate(inventory["file_owners"]):
        raw = f"Synthetic load metadata {index}: Größe 測定\n".encode()
        checksum = hashlib.sha256(raw).hexdigest()
        status, receipt = admin.request(
            "POST",
            "/transfers",
            {
                "target": {"kind": "entity_files", "owner": owner, "parent_id": None},
                "files": [
                    {
                        "file_key": "metadata",
                        "logical_path": f"load-{index}.txt",
                        "size_bytes": str(len(raw)),
                    }
                ],
            },
        )
        if status != 202 or receipt["state"] != "completed":
            raise ValueError("Load metadata transfer was not created")
        transfer = receipt["result"]["value"]
        if admin.chunk(transfer, 0, raw)[0] != 204:
            raise ValueError("Load metadata chunk was not acknowledged")
        operation = admin.finalize(
            fixture, transfer, [{"file_key": "metadata", "sha256": checksum}]
        )
        published = admin.get("/transfers/" + segment(transfer["id"]))
        if published["state"] != "committed" or len(published["published_resources"]) != 1:
            raise ValueError("Load metadata publication did not complete")
        identity = published["published_resources"][0]["id"]
        page = reader.get("/entities/objects/" + segment(owner["id"]) + "/files?limit=50")
        if identity not in {row["id"] for row in page["items"]}:
            raise ValueError("Load principal cannot read its populated file metadata")
        evidence.append(
            {
                "owner": owner,
                "entry_id": identity,
                "operation_id": operation["id"],
                "size_bytes": len(raw),
                "sha256": checksum,
            }
        )
    write_json(fixture.root / "file-metadata-seed.json", {"state": "passed", "files": evidence})
    return evidence
