"""Typed public record, definition and operation cases on native fixtures."""

import json
import time

from files_data import prepare, specimen
from forms_fixture import mutation
from forms_readback import expected
from governance_http import segment


def ready_page(client, path):
    until = time.monotonic() + 120
    while True:
        page = client.get(path)
        if page["page"]["index_status"] == "ready":
            return page
        assert time.monotonic() < until, "Native search projection readiness deadline exceeded"
        time.sleep(0.1)


def container_dataset(client):
    cursor = None
    for _ in range(256):
        page = ready_page(
            client,
            "/entities/datasets?limit=200" + ("&cursor=" + segment(cursor) if cursor else ""),
        )
        for item in page["items"]:
            if json.loads(item["native_metadata"])["storage"]["kind"] == "container":
                return item
        cursor = page["page"]["next_cursor"]
        if cursor is None:
            break
    raise AssertionError("Native dataset fixture has no public container dataset")


def run(fixture, client):
    code = "SDK_" + str(fixture.writer["epoch"]) + "_" + client.surface.upper().replace("-", "_")
    data = prepare(fixture, client, space_code=code)
    record = data["owner"]
    path = "/entities/objects/" + segment(record["id"])
    current = client.get(path)
    for key in ("id", "kind", "type_code", "placement", "properties"):
        assert current[key] == record[key], ("created record readback", key)
    record = current
    assert ready_page(client, "/entities/objects?limit=2")["items"]
    changed = mutation(
        fixture,
        client,
        "PATCH",
        path,
        {"properties": {"FORMS_SCORE": {"kind": "integer", "value": "9007199254741007"}}},
        record["revision"],
    )["result"]["value"]
    assert changed["properties"]["FORMS_SCORE"]["value"] == "9007199254741007"
    status, problem = client.request(
        "PATCH",
        path,
        {"properties": {"FORMS_SCORE": {"kind": "integer", "value": "1"}}},
        record["revision"],
    )
    assert status == 202
    fixture.dispatch(problem["id"])
    stale = client.get("/operations/" + segment(problem["id"]))
    assert stale["state"] == "failed" and stale["error"]["status"] == 412
    child = mutation(fixture, client, "POST", "/entities/objects", specimen(data))["result"][
        "value"
    ]
    relation = mutation(
        fixture,
        client,
        "POST",
        "/relations",
        {
            "kind": "parent_child",
            "source": {"kind": "objects", "id": record["id"]},
            "target": {"kind": "objects", "id": child["id"]},
        },
    )["result"]["value"]
    assert any(item["id"] == relation["id"] for item in client.get(path + "/relations")["items"])
    mutation(
        fixture,
        client,
        "DELETE",
        "/relations/" + segment(relation["id"]),
        None,
        relation["revision"],
    )
    child_path = "/entities/objects/" + segment(child["id"])
    child = client.get(child_path)
    mutation(fixture, client, "DELETE", child_path, None, child["revision"])
    deleted = client.get(child_path)
    assert deleted["lifecycle"] == "trashed"
    restored = mutation(fixture, client, "POST", child_path + "/restore", {}, deleted["revision"])[
        "result"
    ]["value"]
    assert restored["lifecycle"] == "active"
    history = client.get(path + "/history")["items"]
    assert history
    # Native archive/unarchive of a container dataset is a verified no-op. No
    # physical archive backend is configured or claimed by this fixture.
    container = container_dataset(client)
    archive_path = "/entities/datasets/" + segment(container["id"]) + "/lifecycle"
    noop = mutation(
        fixture, client, "POST", archive_path, {"action": "archive"}, container["revision"]
    )
    assert noop["state"] == "completed"
    for plural, route, identifier in (
        ("types", "/types/objects", "code"),
        ("properties", "/property-definitions", "code"),
        ("vocabularies", "/vocabularies", "code"),
    ):
        page = client.get(route + "?limit=2")
        assert page["items"], plural
        value = client.get(route + "/" + segment(page["items"][0][identifier]))
        if plural == "vocabularies":
            client.get(route + "/" + segment(value[identifier]) + "/terms?limit=2")
    models = client.get("/models")["items"]
    assert models
    model = client.get("/models/" + segment(models[0]["id"]))
    client.get("/models/" + segment(model["id"]) + "/bundle")
    preview = client.preview(
        {"kind": "catalog_release", "schema_release_id": data["release"]["id"]},
        client.get("/capabilities")["model_revision"],
    )
    assert client.get("/model-previews/" + segment(preview["id"])) == preview
    assert client.get("/model-applications")["items"]
    client.get("/operations?limit=2")
    status, queued = client.request("POST", "/entities/objects", specimen(data))
    assert status == 202 and queued["state"] == "queued"
    status, cancelled = client.request(
        "POST",
        "/operations/" + segment(queued["id"]) + "/cancel",
        {"reason": "Explicit SDK cancellation case"},
        queued["revision"],
    )
    assert status == 202 and cancelled["state"] == "completed"
    assert client.get("/operations/" + segment(queued["id"]))["state"] == "cancelled"
    data["record_checks"] = {
        "record": expected(client.get(path)),
        "precise_value": changed["properties"]["FORMS_SCORE"]["value"],
        "stale_operation": stale["id"],
        "history_entries": len(history),
        "archive_scope": "native container no-op",
        "cancelled_operation": queued["id"],
    }
    return data
