"""Independent Java history comparison with complete public interval pagination."""

from compatibility_comparison import Graph
from compatibility_history_comparison import history as compare_history
from compatibility_oracle import fetch
from governance_http import segment
from native_oracle import dto, request_identities


def public(client, identity, *, limit=2):
    entries, pages, cursor = [], [], None
    while True:
        path = "/entities/objects/" + segment(identity) + f"/history?limit={limit}"
        if cursor is not None:
            path += "&cursor=" + segment(cursor)
        page = client.get(path)
        pages.append(page)
        entries.extend(page["items"])
        assert len(entries) <= 8192
        cursor = page["page"]["next_cursor"]
        if cursor is None:
            break
        assert cursor not in [p["page"]["next_cursor"] for p in pages[:-1]]
    assert len(entries) == len({e["id"] for e in entries})
    return entries, pages


def compare(reference, histories):
    """Call only after Java is the sole active native writer."""
    token = reference.login()
    try:
        records = reference.rpc(
            "getSamples",
            request_identities(
                [
                    token,
                    [dto("sample.id.SamplePermId", permId=i) for i in histories],
                    fetch(
                        "sample",
                        "Sample",
                        history=fetch("history", "HistoryEntry", author=fetch("person", "Person")),
                    ),
                ]
            ),
        )
        graph = Graph(records)
        samples = {graph.identity(value): value for value in records.values()}
        assert set(samples) == set(histories)
        codes = reference.rows("openbis_prod", "SELECT code FROM property_types ORDER BY code")
        assert len(codes) <= 8192
        definitions = reference.rpc(
            "getPropertyTypes",
            request_identities(
                [
                    token,
                    [dto("property.id.PropertyTypePermId", permId=r["code"]) for r in codes],
                    fetch("property", "PropertyType"),
                ]
            ),
        )
        native = {
            "records": {"objects": samples},
            "definitions": {"properties": definitions},
            "person_ids": reference.rows(
                "openbis_prod", "SELECT id,user_id FROM persons ORDER BY id"
            ),
        }
        comparisons = compare_history(
            native, {"history": {"objects:" + k: v for k, v in histories.items()}}
        )
        expected = {k: v["native"] for k, v in comparisons.items()}
        actual = {k: v["openmis"] for k, v in comparisons.items()}
        assert expected == actual
        return {
            "native_origin": "native-api",
            "openmis_origin": "public-http",
            "native": expected,
            "openmis": actual,
            "native_api_omissions_retained_by_openmis": {
                k: v["native_api_omissions_retained_by_openmis"] for k, v in comparisons.items()
            },
        }
    finally:
        reference.rpc("logout", [token])
