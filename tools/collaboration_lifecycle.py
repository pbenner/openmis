"""Delete/restore and later Java edits across physically exclusive generations."""

from collaboration_history import compare as compare_history
from collaboration_history import public as public_history
from collaboration_native import create, fault, path, readback
from collaboration_recovery import history, multiset
from compatibility_comparison import Graph
from compatibility_oracle import fetch
from files_http import FileClient
from forms_fixture import mutation
from forms_readback import read
from governance_http import segment
from native_oracle import dto, request_identities


def denied(fixture, client, method, record, *, suffix="", body=None, expected_status):
    before = fixture.preserve()
    status, receipt = client.request(method, path(record) + suffix, body, record["revision"])
    if status == 202:
        fixture.dispatch(receipt["id"])
        receipt = client.get("/operations/" + segment(receipt["id"]))
        assert receipt["state"] == "failed" and receipt["error"]["status"] == expected_status, (
            receipt
        )
        state = receipt["state"]
    else:
        assert status == expected_status, (status, receipt)
        state = "rejected"
    after = fixture.preserve()
    assert before == after
    return {
        "admission_status": status,
        "operation_state": state,
        "native_state": {"before": before, "after": after},
        "successful_history_entries_added": 0,
    }


def native_deletion(reference, identity):
    token = reference.login()
    try:
        result = reference.rpc(
            "searchDeletions",
            request_identities(
                [
                    token,
                    dto("deletion.search.DeletionSearchCriteria", operator="AND", criteria=[]),
                    fetch(
                        "deletion", "Deletion", deletedObjects=fetch("deletion", "DeletedObject")
                    ),
                ]
            ),
        )
        graph = Graph(result)
        deleted = [
            graph.object(obj)
            for item in result["objects"]
            for obj in graph.object(item)["deletedObjects"]
        ]
        matches = [obj for obj in deleted if graph.object(obj["id"])["permId"] == identity]
        assert len(matches) <= 1
        if not matches:
            return None
        omitted = reference.rpc(
            "getSamples",
            request_identities(
                [
                    token,
                    [dto("sample.id.SamplePermId", permId=identity)],
                    fetch("sample", "Sample"),
                ]
            ),
        )
        assert not omitted, (
            "The trash-specific SQL supplement requires the observed native API omission"
        )
        return {
            "id": graph.object(matches[0]["id"])["permId"],
            "type": matches[0]["entityTypeCode"],
            "lifecycle": "trashed",
        }
    finally:
        reference.rpc("logout", [token])


def observed(fixture, client, record):
    current = client.get(path(record))
    intervals, _ = public_history(client, record["id"])
    edges = client.get(path(record) + "/relations?limit=100")["items"]
    relations = {"parents": [], "children": []}
    for edge in edges:
        if edge["kind"] != "parent_child":
            continue
        if edge["source"]["id"] == record["id"]:
            relations["children"].append(edge["target"]["id"])
        elif edge["target"]["id"] == record["id"]:
            relations["parents"].append(edge["source"]["id"])
    return current, intervals, {k: sorted(v) for k, v in relations.items()}


def compare_state(fixture, current, intervals, relations, prior, receipt):
    """The HTTP observations precede handback; Java is now the sole writer."""
    identity = current["id"]
    deletion = native_deletion(fixture.reference, identity)
    state = "trashed" if deletion is not None else "active"
    assert state == current["lifecycle"]
    retained = history(fixture, identity)
    assert not multiset(prior) - multiset(retained)
    if deletion is not None:
        from collaboration_trash import compare as compare_trash

        public = {"id": identity, "type": current["type_code"], "lifecycle": current["lifecycle"]}
        assert deletion == public
        return {
            **compare_trash(fixture.reference, current, intervals, relations),
            "operation_state": receipt["state"],
            "lifecycle": state,
            "trash_api": {
                "native_origin": "native-api",
                "openmis_origin": "public-http",
                "native": deletion,
                "openmis": public,
                "method": "searchDeletions",
            },
            "get_samples_omits_trashed_record": True,
            "preexisting_history_preserved": True,
            "native_attribution_preserved": True,
            "invented_native_history": False,
        }
    native = read(fixture.reference, [identity])[identity]
    native_relations = {k: native[k] for k in ("parents", "children")}
    assert native_relations == relations, (native_relations, relations)
    return {
        "operation_state": receipt["state"],
        "lifecycle": state,
        "record": readback(fixture.reference, current),
        "relationships": {
            "native_origin": "native-api",
            "openmis_origin": "public-http",
            "native": native_relations,
            "openmis": relations,
        },
        "history": compare_history(fixture.reference, {identity: intervals}),
        "preexisting_history_preserved": True,
        "native_attribution_preserved": True,
        "invented_native_history": False,
    }


def legacy_edit(reference, record):
    token = reference.login()
    try:
        reference.rpc(
            "updateSamples",
            request_identities(
                [
                    token,
                    [
                        dto(
                            "sample.update.SampleUpdate",
                            sampleId=dto("sample.id.SamplePermId", permId=record["id"]),
                            properties={"FORMS_SCORE": "9007199254741007"},
                        )
                    ],
                ]
            ),
        )
    finally:
        reference.rpc("logout", [token])


def lifecycle(fixture, client, data):
    parent, record = create(fixture, client, data), create(fixture, client, data)
    mutation(
        fixture,
        client,
        "POST",
        "/relations",
        {
            "kind": "parent_child",
            "source": {"kind": "objects", "id": parent["id"]},
            "target": {"kind": "objects", "id": record["id"]},
        },
    )
    record = client.get(path(record))
    record = mutation(
        fixture,
        client,
        "PATCH",
        path(record),
        {
            "properties": {"FORMS_SCORE": {"kind": "integer", "value": "9007199254741003"}},
        },
        record["revision"],
    )["result"]["value"]
    prior = history(fixture, record["id"])
    assert prior
    _, _, initial_relations = observed(fixture, client, record)
    assert initial_relations["parents"] == [parent["id"]]
    observer = FileClient(fixture.ready, principal="fixture_observer")
    denials = {"observer_delete": denied(fixture, observer, "DELETE", record, expected_status=404)}
    frozen = create(fixture, client, data)
    fault(
        fixture,
        {
            "kind": "canonical_drift",
            "record": frozen["id"],
            "dimension": "lifecycle",
            "destination": None,
        },
    )
    frozen = client.get(path(frozen))
    denials["protected_delete"] = denied(fixture, client, "DELETE", frozen, expected_status=403)
    deleted = mutation(fixture, client, "DELETE", path(record), None, record["revision"])
    trashed, intervals, relations = observed(fixture, client, record)
    assert trashed["lifecycle"] == "trashed"
    denials["stale_restore"] = denied(
        fixture, client, "POST", record, suffix="/restore", body={}, expected_status=412
    )
    fixture.leave()
    actions = {"delete": compare_state(fixture, trashed, intervals, relations, prior, deleted)}
    fixture.enter()
    client.rebind(fixture.ready)
    trashed = client.get(path(record))
    restored = mutation(fixture, client, "POST", path(record) + "/restore", {}, trashed["revision"])
    active, intervals, relations = observed(fixture, client, record)
    assert active["lifecycle"] == "active" and relations == initial_relations
    fixture.leave()
    actions["restore"] = compare_state(fixture, active, intervals, relations, prior, restored)
    legacy_edit(fixture.reference, active)
    native_after = read(fixture.reference, [record["id"]])[record["id"]]
    assert native_after["properties"]["FORMS_SCORE"] == "9007199254741007"
    fixture.enter()
    client.rebind(fixture.ready)
    current, final_intervals, final_relations = observed(fixture, client, record)
    assert current["properties"]["FORMS_SCORE"] == {"kind": "integer", "value": "9007199254741007"}
    assert final_relations == initial_relations
    fixture.leave()
    order = [
        "openmis" if t["retired_family"] == "legacy" else "legacy"
        for t in fixture.cycles.transitions
    ]
    return {
        "actions": actions,
        "denied": denials,
        "roundtrip": {
            "family_order": order,
            "overlapping_writers": False,
            "legacy_edit": readback(fixture.reference, current),
            "history": compare_history(fixture.reference, {record["id"]: final_intervals}),
        },
    }
