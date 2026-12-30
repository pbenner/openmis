"""Independent native reads and explicit production projection steps for acceptance."""

import json
import subprocess

from compatibility_fixture import private
from governance_http import segment
from native_fixture import write_json


def projection(fixture, steps=0, *, legacy=False):
    number = len(list(fixture.root.glob("projection-observation-*.json")))
    name = f"projection-observation-{number}.json"
    core = fixture.broker_core
    if legacy:
        assert steps == 0
        epoch = fixture.rows("SELECT epoch FROM openmis_control.installation WHERE singleton")
        core = dict(fixture.core, epoch=epoch[0]["epoch"])
    config = (fixture.root if legacy else fixture.ipc) / ("private-" + name)
    private(
        config,
        json.dumps(
            {
                "format": "openmis.governance-worker/1",
                "fixture_only": True,
                "core": core,
                "action": {"kind": "search_projection", "steps": steps},
            }
        )
        + "\n",
    )
    if legacy:
        result = subprocess.run(
            [str(fixture.executable), "governance-worker", "--settings", str(config)],
            capture_output=True,
            text=True,
            timeout=120,
        )
    else:
        result = fixture.reference.engine(
            [
                "exec",
                fixture.broker,
                fixture.writer["worker"],
                "governance-worker",
                "--settings",
                "/ipc/" + config.name,
            ],
            check=False,
            timeout=180,
        )
    if result.returncode:
        (fixture.root / (name + ".stderr.log")).write_text(result.stderr)
        raise ValueError("Production projection observation failed; private evidence retained")
    observed = json.loads(result.stdout)
    write_json(fixture.root / name, observed)
    return observed


def ready(fixture):
    for _ in range(32):
        observed = projection(fixture, 16)
        if observed["status"] == "ready":
            return observed
    raise AssertionError("Production projection did not finish its bounded native scan")


def canonical(fixture, client):
    """Enumerate native IDs privately, then use direct reads independent of indexing."""
    rows = fixture.reference.rows(
        "openbis_prod", "SELECT perm_id FROM samples_all ORDER BY perm_id LIMIT 4097"
    )
    assert len(rows) <= 4096
    items = []
    for row in rows:
        status, value = client.request("GET", "/entities/objects/" + segment(row["perm_id"]))
        assert status in {200, 404}, (status, value)
        if status == 200:
            items.append(value)
    return items


def search(client, request=None):
    request = {"kinds": ["objects"], "limit": 200, **(request or {})}
    pages, items, cursor = [], [], None
    while True:
        status, page = client.request(
            "POST", "/search", dict(request, **({"cursor": cursor} if cursor else {}))
        )
        assert status == 200 and page["page"]["index_status"] == "ready", (status, page)
        pages.append(page)
        items.extend(page["items"])
        assert len(items) <= 4096
        cursor = page["page"]["next_cursor"]
        if cursor is None:
            return items, pages


def observe(client, expected, hidden, request=None):
    items, pages = search(client, request)
    actual = sorted(r["id"] for r in items)
    expected_ids = sorted(r["id"] for r in expected)
    assert actual == expected_ids
    assert len(actual) == len(set(actual))
    exposed = json.dumps(pages)
    assert not any(identity in exposed for identity in hidden)
    assert all(
        set(p) == {"items", "page"}
        and set(p["page"]) == {"has_more", "next_cursor", "index_status", "index_generation"}
        for p in pages
    )
    return {
        "returned_ids": actual,
        "canonical_expected_ids": expected_ids,
        "canonical_origin": "private-native-id-inventory-and-direct-authorized-http-reads",
        "pages": pages,
        "hidden_identity_disclosed": False,
        "unfiltered_count_disclosed": False,
        "canonical_access_rechecked": True,
        "canonical_predicate_rechecked": True,
    }


def incomplete(client, expected):
    status, page = client.request("POST", "/search", {"kinds": ["objects"]})
    assert status == 200 and page["page"]["index_status"] == expected, (status, page)
    assert not page["items"] and "index_generation" not in page["page"]
    return {"status": expected, "complete_results_claimed": False, "response": page}


def poison(fixture, first, second):
    """Corrupt one derived candidate only; native values and publication stay intact."""
    query = (
        "SELECT f.* FROM openmis_control.search_field f "
        "JOIN openmis_control.search_projection_state s USING(generation) "
        "WHERE f.kind='objects' AND f.field='code' AND f.id='" + first + "'"
    )
    before = fixture.rows(query)
    assert len(before) == 1
    write_json(fixture.root / "projection-code-before.json", before)
    fixture.control(
        "UPDATE openmis_control.search_field a SET "
        "value_document=b.value_document,equality_key=b.equality_key,"
        "order_key=b.order_key,text_value=b.text_value FROM openmis_control.search_field b "
        "WHERE a.generation=b.generation AND a.kind=b.kind AND a.field=b.field "
        "AND a.kind='objects' AND a.field='code' AND a.id='"
        + first
        + "' AND b.id='"
        + second
        + "';"
    )
    after = fixture.rows(query)
    assert after != before
    write_json(fixture.root / "projection-code-injected.json", after)
    return query, before


def restore(fixture, query, before):
    row = json.dumps(before[0]).replace("'", "''")
    fixture.control(
        "WITH b AS (SELECT * FROM json_populate_record(NULL::openmis_control.search_field,'"
        + row
        + "'::json)) UPDATE openmis_control.search_field a SET "
        "value_document=b.value_document,equality_key=b.equality_key,"
        "order_key=b.order_key,text_value=b.text_value FROM b "
        "WHERE a.generation=b.generation AND a.kind=b.kind AND a.id=b.id AND a.field=b.field;"
    )
    assert fixture.rows(query) == before
