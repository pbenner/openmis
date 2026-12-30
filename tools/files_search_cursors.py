"""Native search paging and cursor invalidation across real writer handovers."""

import json
from copy import deepcopy
from urllib.parse import urlencode

from compatibility_fixture import private
from files_data import prepare
from files_http import FileClient
from files_search_predicates import ready_search, scalar
from forms_fixture import mutation
from native_fixture import write_json


def foreign(fixture, request, token):
    settings = {
        "format": "openmis.governance-worker/1",
        "fixture_only": True,
        "core": fixture.broker_core,
        "action": {"kind": "search_foreign_cursor", "request": request, "token": token},
    }
    path = fixture.ipc / "foreign-search-cursor.json"
    private(path, json.dumps(settings) + "\n")
    result = fixture.reference.engine(
        [
            "exec",
            fixture.broker,
            fixture.writer["worker"],
            "governance-worker",
            "--settings",
            "/ipc/" + path.name,
        ],
        check=False,
    )
    if result.returncode:
        (fixture.root / "foreign-search-cursor.stderr.log").write_text(result.stderr)
        raise ValueError("Foreign cursor observation failed; private evidence retained")
    return json.loads(result.stdout)


def run(fixture, client, _size):
    data = prepare(fixture, client)
    ids = [data["owner"]["id"]]
    for _ in range(5):
        result = mutation(
            fixture,
            client,
            "POST",
            "/entities/objects",
            {
                "type_code": "FORMS_SPECIMEN",
                "placement": {"kind": "space", "parent_id": data["forms"]["space"]["id"]},
                "properties": data["owner"]["properties"],
                "process_context": data["forms"]["context"],
            },
        )
        ids.append(result["result"]["value"]["id"])
    expected = sorted(ids)
    canonical = fixture.reference.rows(
        "openbis_prod",
        "SELECT s.perm_id FROM samples_all s JOIN spaces p ON p.id=s.space_id WHERE p.code='"
        + data["forms"]["space"]["id"].replace("'", "''")
        + "' ORDER BY s.perm_id",
    )
    assert [r["perm_id"] for r in canonical] == expected
    expression = {
        "kind": "predicate",
        "field": "location",
        "operator": "eq",
        "value": scalar("text", data["forms"]["space"]["id"]),
    }
    request = {
        "kinds": ["objects"],
        "filter": expression,
        "sort": [{"field": "property:FORMS_SCORE", "direction": "asc"}],
        "limit": 2,
    }
    first = ready_search(client, request)
    pages = [first]
    token = first["page"]["next_cursor"]
    assert token
    next_token = token
    while next_token is not None:
        assert len(pages) < 10, "Search fixture paging exceeded its independent record bound"
        status, page = client.request("POST", "/search", dict(request, cursor=next_token))
        assert status == 200 and page["page"]["index_status"] == "ready", (status, page)
        pages.append(page)
        next_token = page["page"]["next_cursor"]
    assert [r["id"] for p in pages for r in p["items"]] == expected
    changed = {}
    variants = {
        "query": "no-native-record-has-this-query",
        "filter": {"kind": "predicate", "field": "code", "operator": "is_set"},
        "kinds": ["datasets"],
        "sort": [{"field": "id", "direction": "desc"}],
        "limit": 1,
    }
    for label, value in variants.items():
        invalid = dict(deepcopy(request), cursor=token)
        invalid[label] = value
        status, body = client.request("POST", "/search", invalid)
        assert status == 400 and "items" not in body, (label, status, body)
        changed[label] = {"status": status, "items": [], "response": body}
    observer = FileClient(fixture.ready, "fixture_observer")
    for label, selected, cursor in (
        ("principal", observer, token),
        ("malformed_token", client, "not-a-cursor"),
    ):
        status, body = selected.request("POST", "/search", dict(request, cursor=cursor))
        assert status == 400 and "items" not in body, (label, status, body)
        changed[label] = {"status": status, "items": [], "response": body}
    changed["installation"] = foreign(fixture, request, token)
    broad = dict(request, limit=200)
    status, search = client.request("POST", "/search", broad)
    assert status == 200
    listed = client.get(
        "/entities/objects?"
        + urlencode(
            {"filters": json.dumps(expression), "sort": json.dumps(request["sort"]), "limit": 200}
        )
    )
    assert listed["items"] == search["items"]
    before = first["page"]["index_generation"]
    write_json(
        fixture.root / "cursor-before-handover.json",
        {"pages": pages, "changed_cursor": changed, "canonical": canonical},
    )
    fixture.leave()
    fixture.enter()
    client.rebind(fixture.ready)
    status, stale = client.request("POST", "/search", dict(request, cursor=token))
    assert status == 409 and stale["code"] == "stale_cursor", (status, stale)
    changed["generation"] = {
        "status": status,
        "code": stale["code"],
        "items": [],
        "response": stale,
    }
    after = ready_search(client, broad)
    assert after["page"]["index_generation"] != before
    assert [r["id"] for r in after["items"]] == expected
    fixture.client_observations = observer.observations
    return {
        "pages": [dict(p, index_status=p["page"]["index_status"]) for p in pages],
        "expected_ids_in_order": expected,
        "canonical_rows": canonical,
        "changed_cursor": changed,
        "sort_tie_breaker": "id",
        "listing_filter_ids": [r["id"] for r in listed["items"]],
        "search_filter_ids": [r["id"] for r in search["items"]],
        "before_handover_generation": before,
        "after_handover_generation": after["page"]["index_generation"],
    }
