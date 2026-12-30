"""Real search permissions, stale candidates, publication barriers and handover."""

from files_data import prepare, specimen
from files_guidance_setup import fault
from files_http import FileClient
from files_search_observations import (
    canonical,
    incomplete,
    observe,
    poison,
    projection,
    ready,
    restore,
)
from forms_fixture import mutation
from governance_http import segment
from native_fixture import write_json


def run(fixture, client, _size):
    assert fixture.settings["background_projection"] is False
    data = prepare(fixture, client)
    other_space = mutation(
        fixture,
        client,
        "POST",
        "/entities/spaces",
        {"code": f"SEARCH_{fixture.writer['epoch']}", "description": "Search hidden reference"},
    )["result"]["value"]
    hidden = mutation(
        fixture, client, "POST", "/entities/objects", specimen(data, other_space["id"])
    )["result"]["value"]
    linked_body = specimen(data)
    reference = {"kind": "object", "value": {"kind": "objects", "id": hidden["id"]}}
    linked_body["properties"]["FORMS_REFERENCE"] = reference
    linked = mutation(fixture, client, "POST", "/entities/objects", linked_body)["result"]["value"]
    before = ready(fixture)
    observer = FileClient(fixture.ready, "fixture_observer")
    visible = canonical(fixture, observer)
    hidden_ids = {data["owner"]["id"], hidden["id"], linked["id"]}
    assert not hidden_ids.intersection(r["id"] for r in visible)
    reads = {"initial": observe(observer, visible, hidden_ids)}
    all_records = canonical(fixture, client)
    assert hidden["id"] in {r["id"] for r in all_records}
    assert linked["id"] in {r["id"] for r in all_records}

    # A stale/untrue candidate must not replace the current canonical predicate.
    query, saved = poison(fixture, data["owner"]["id"], hidden["id"])
    try:
        expected = [r for r in all_records if r["code"] == hidden["code"]]
        assert len(expected) == 1 and expected[0]["id"] == hidden["id"]
        reads["predicate_changed_after_indexing"] = observe(
            client,
            expected,
            set(),
            {
                "filter": {
                    "kind": "predicate",
                    "field": "code",
                    "operator": "eq",
                    "value": {"kind": "text", "value": hidden["code"]},
                }
            },
        )
        reads["predicate_changed_after_indexing"]["fault_scope"] = "derived candidate code only"
    finally:
        restore(fixture, query, saved)

    ref_query = {
        "filter": {
            "kind": "predicate",
            "field": "property:FORMS_REFERENCE",
            "operator": "eq",
            "value": reference,
        }
    }
    observe(client, [linked], set(), ref_query)
    access = {"kind": "workspace_access", "writable_space": data["forms"]["space"]["id"]}
    fault(fixture, access)
    try:
        current = canonical(fixture, client)
        assert hidden["id"] not in {r["id"] for r in current}
        assert linked["id"] in {r["id"] for r in current}
        status, denied = client.request("GET", "/entities/objects/" + segment(hidden["id"]))
        assert status == 404
        reads["permission_revoked_after_indexing"] = observe(client, current, {hidden["id"]})
        reads["permission_revoked_after_indexing"]["direct_hidden_read"] = {
            "status": status,
            "response": denied,
        }
        expected = [r for r in current if r["properties"].get("FORMS_REFERENCE") == reference]
        assert not expected
        reads["reference_target_revoked"] = observe(client, expected, {hidden["id"]}, ref_query)
    finally:
        fault(fixture, access, restore=True)
    assert projection(fixture)["generation"] == before["generation"]
    write_json(fixture.root / "search-authorization-reads.json", reads)

    # Only the actual public mutation and completed durable event can add a row.
    count_sql = (
        "SELECT count(*) AS n FROM openmis_control.search_record WHERE generation='"
        + before["generation"]
        + "'"
    )
    count = fixture.rows(count_sql)
    status, queued = client.request("POST", "/entities/objects", specimen(data))
    assert status == 202 and queued["state"] == "queued"
    ready(fixture)
    assert fixture.rows(count_sql) == count
    assert not fixture.rows(
        "SELECT operation_id FROM openmis_control.search_pending WHERE operation_id='"
        + queued["id"]
        + "'"
    )
    dispatched = fixture.dispatch(queued["id"], "after_commit_decision")
    assert dispatched["dispatch_status"] == "recovering", dispatched
    index = {"unavailable": incomplete(client, "unavailable")}
    dispatched = fixture.dispatch(queued["id"], resume_decided=True)
    assert dispatched["dispatch_status"] == "completed", dispatched
    complete = client.get("/operations/" + queued["id"])
    assert complete["state"] == "completed"
    created = complete["result"]["value"]
    ready(fixture)
    indexed = fixture.rows(count_sql + " AND kind='objects' AND id='" + created["id"] + "'")
    assert indexed == [{"n": 1}]
    assert fixture.rows(count_sql) == [{"n": count[0]["n"] + 1}]
    write_json(
        fixture.root / "search-publication-observations.json",
        {"queued": queued, "complete": complete, "indexed_rows": indexed, "index": index},
    )

    fixture.leave()
    legacy = projection(fixture, legacy=True)
    assert legacy["status"] == "unavailable"
    index["legacy_return"] = dict(legacy, complete_results_claimed=False)
    fixture.enter()
    client.rebind(fixture.ready)
    index["rebuilding"] = incomplete(client, "rebuilding")
    status, direct = client.request("GET", "/entities/objects/" + segment(created["id"]))
    assert status == 200 and direct["id"] == created["id"]
    after = ready(fixture)
    assert after["generation"] != before["generation"]
    index["rebuilt"] = dict(
        observe(client, canonical(fixture, client), set()), status=after["status"]
    )
    fixture.client_observations = observer.observations
    return {
        "seeded_hidden_count": len(hidden_ids),
        "reads": reads,
        "index": index,
        "before_handover_generation": before["generation"],
        "after_handover_generation": after["generation"],
        "direct_identifier_during_rebuild": {"status": status, "response": direct},
        "pending_operation_indexed": False,
        "completed_operation_indexed_once": True,
        "completed_operation": complete,
    }
