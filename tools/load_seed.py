"""Seed representative records through native Java APIs between verified handovers."""

import hashlib
import json

from compatibility_fixture import private
from files_http import FileClient
from forms_fixture import mutation, prepare
from forms_readback import read
from native_fixture import digest, write_json
from native_oracle import dto, request_identities, type_id


def creations(start, stop, previous, space):
    result = []
    for index in range(start, stop):
        properties = {
            "FORMS_SCORE": str(9_007_199_254_740_993 + index),
            "FORMS_STAGE": "RECEIVED" if index % 2 else "REVIEWED",
            "FORMS_NOTES": f"load seed {index}: Größe 測定 — "
            + "Synthetic specimen metadata. " * (1 + index % 8),
        }
        # Link to a distinct existing record from the preceding batch. A global
        # first-record anchor produced 33k incoming references at baseline scale
        # and correctly exceeded the bounded canonical-record read budget.
        anchor = previous[index % len(previous)] if previous else None
        if anchor is not None and index % 3 == 0:
            properties["FORMS_REFERENCE"] = anchor
        creation = dto(
            "sample.create.SampleCreation",
            typeId=type_id("FORMS_SPECIMEN"),
            spaceId=dto("space.id.SpacePermId", permId=space),
            properties=properties,
        )
        if anchor is not None and index % 10 == 0:
            creation["parentIds"] = [dto("sample.id.SamplePermId", permId=anchor)]
        result.append(creation)
    return result


def seed(fixture, count):
    if type(count) is not int or not 32 <= count <= 1_000_000:
        raise ValueError("An explicit bounded native load population is required")
    client = FileClient(fixture.ready)
    data = prepare(fixture, client)
    observer = fixture.ready["sessions"]["fixture_observer:bearer"]["identity_id"]
    grant = mutation(
        fixture,
        client,
        "POST",
        "/grants",
        {
            "subject": {"kind": "identity", "id": observer},
            "role": "USER",
            "scope": {"kind": "space", "entity_id": data["space"]["id"]},
        },
    )["result"]["value"]
    existing = fixture.reference.rows(
        "openbis_prod",
        "SELECT count(*) AS count FROM samples_all s JOIN sample_types t ON t.id=s.saty_id WHERE t.code='FORMS_SPECIMEN'",
    )[0]["count"]
    if existing:
        raise ValueError("Native load seeding requires a fresh object-type population")
    fixture.leave()
    reference = fixture.reference
    token = reference.login()
    previous = []
    try:
        for start in range(0, count, 256):
            batch = creations(start, min(start + 256, count), previous, data["space"]["id"])
            created = reference.rpc("createSamples", request_identities([token, batch]))
            if not isinstance(created, list) or len(created) != len(batch):
                raise ValueError("Native API did not acknowledge the complete seed batch")
            previous = [row["permId"] for row in created]
            write_json(
                fixture.root / "seed-progress.json",
                {"state": "seeding", "created": start + len(created), "target": count},
            )
            if start == 0 or (start // 256) % 40 == 0:
                print(f"Native API seeded {start + len(created)} / {count} records", flush=True)
    finally:
        reference.rpc("logout", [token])
    ids = [
        row["id"]
        for row in reference.rows(
            "openbis_prod",
            "SELECT s.perm_id AS id FROM samples_all s JOIN sample_types t ON t.id=s.saty_id WHERE s.del_id IS NULL AND t.code='FORMS_SPECIMEN' ORDER BY s.perm_id COLLATE \"C\"",
        )
    ]
    if len(ids) != count or len(set(ids)) != count:
        raise ValueError("Native seed population differs from the requested record count")
    sample_ids = sorted(set(ids[:8] + ids[count // 2 : count // 2 + 8] + ids[-8:]))
    sampled = read(reference, sample_ids)
    if any(
        row["type"] != "FORMS_SPECIMEN"
        or not row["properties"].get("FORMS_NOTES", "").startswith("load seed ")
        for row in sampled.values()
    ):
        raise ValueError("Independent native API seed readback differs")
    write_json(fixture.root / "seed-java-readback.json", sampled)
    populated = reference.rows(
        "openbis_prod",
        "SELECT count(*) AS count FROM samples_all s JOIN sample_types t ON t.id=s.saty_id JOIN sample_properties v ON v.samp_id=s.id JOIN sample_type_property_types a ON a.id=v.stpt_id JOIN property_types p ON p.id=a.prty_id WHERE s.del_id IS NULL AND t.code='FORMS_SPECIMEN' AND p.code='FORMS_NOTES' AND v.value IS NOT NULL AND v.value<>''",
    )[0]["count"]
    high = reference.rows(
        "openbis_prod", "SELECT coalesce(max(id),0) AS high FROM sample_properties_history"
    )[0]["high"]
    if populated != count:
        raise ValueError("Every load target requires an initial nonempty mutable property")
    fixture.enter()
    seed_path = fixture.root / "seed-receipt.json"
    receipt = {
        "format": "openmis.load-seed/1",
        "state": "passed",
        "fixture_only": True,
        "installation_id": reference.prefix,
        "epoch": fixture.writer["epoch"],
        "system_identifier": reference.rows(
            "postgres", "SELECT system_identifier::text FROM pg_control_system()"
        )[0]["system_identifier"],
        "record_count": count,
        "ids_sha256": hashlib.sha256("\n".join(ids).encode()).hexdigest(),
        "type_code": "FORMS_SPECIMEN",
        "mutation_property": "FORMS_NOTES",
        "mutation_kind": "multiline_text",
        "nonempty_mutation_property_count": populated,
        "history_high_watermark": high,
        "seed_api": "native-java-v3-createSamples",
        "sampled_native_readback_count": len(sample_ids),
        "session_identity_id": observer,
        "workspace_grant": grant,
        "preparation": str(reference.root / "preparation.json"),
    }
    write_json(seed_path, receipt)
    inventory = {
        "format": "openmis.load-inventory/1",
        "kind": "objects",
        "type_code": "FORMS_SPECIMEN",
        "mutation_property": "FORMS_NOTES",
        "mutation_kind": "multiline_text",
        "ids": ids,
        "seed_receipt": str(seed_path),
        "seed_receipt_sha256": digest(seed_path),
        "file_owners": [{"kind": "objects", "id": value} for value in ids[:16]],
        "search_queries": [
            {
                "kinds": ["objects"],
                "limit": 50,
                "filter": {
                    "kind": "predicate",
                    "field": "property:FORMS_SCORE",
                    "operator": "gte",
                    "value": {
                        "kind": "integer",
                        "value": str(9_007_199_254_740_993 + count * index // 16),
                    },
                },
            }
            for index in range(16)
        ],
    }
    path = fixture.root / "inventory.json"
    private(path, json.dumps(inventory) + "\n")
    return path, inventory, receipt
