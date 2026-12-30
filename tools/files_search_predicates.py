"""Original query cases evaluated by Rust, plus public native-property queries."""

import json
import time

from compatibility_fixture import private
from files_data import prepare
from native_fixture import write_json


def scalar(kind, value):
    return {"kind": kind, "value": value}


def array(kind, values):
    return {"kind": "array", "element_kind": kind, "values": values}


def predicate(field, operator, value=None, **extra):
    result = {"kind": "predicate", "field": "property:" + field, "operator": operator, **extra}
    if value is not None:
        result["value"] = value
    return result


def inputs():
    kinds = {
        "TEXT": "text",
        "SCORE": "integer",
        "REAL": "real",
        "JSON": "json",
        "DATE": "date",
        "TIME": "timestamp",
        "ARRAY": "integer",
        "SET": "object",
    }
    schema = {
        code: {
            "kind": kind,
            "multiplicity": {"ARRAY": "ordered_array", "SET": "unordered_set"}.get(code, "single"),
            "vocabulary": None,
        }
        for code, kind in kinds.items()
    }
    cases = {}

    def add(name, properties, expression):
        cases[name] = {"properties": properties, "request": {"filter": expression}}

    x = scalar("text", "x")
    for op in ("eq", "ne", "is_set", "is_null"):
        add("absent_" + op, {}, predicate("TEXT", op, x if op in {"eq", "ne"} else None))
    add("not_absent_eq", {}, {"kind": "not", "filter": predicate("TEXT", "eq", x)})
    for label, value in (("null", None), ("empty_text", scalar("text", ""))):
        for op in ("is_set", "is_null"):
            add(label + "_" + op, {"TEXT": value}, predicate("TEXT", op))
    add("json_null_is_null", {"JSON": scalar("json", "null")}, predicate("JSON", "is_null"))
    add(
        "large_integer_gt",
        {"SCORE": scalar("integer", "9007199254740993")},
        predicate("SCORE", "gt", scalar("integer", "9007199254740992")),
    )
    add(
        "precise_decimal_gt",
        {"REAL": scalar("real", "1.00000000000000000001")},
        predicate("REAL", "gt", scalar("real", "1")),
    )
    text = {"TEXT": scalar("text", "Größe · 測定")}
    for label, op, value in (
        ("unicode_contains", "contains", "測定"),
        ("contains_case_sensitive", "contains", "größe"),
        ("starts_with", "starts_with", "Größe"),
    ):
        add(label, text, predicate("TEXT", op, scalar("text", value)))
    add(
        "date_order",
        {"DATE": scalar("date", "2026-12-29")},
        predicate("DATE", "gt", scalar("date", "2026-12-28")),
    )
    add(
        "timestamp_same_instant",
        {"TIME": scalar("timestamp", "2026-12-29T13:00:00+01:00")},
        predicate("TIME", "eq", scalar("timestamp", "2026-12-29T12:00:00Z")),
    )
    ordered = array("integer", [scalar("integer", "1"), None])
    add(
        "ordered_array_reversed_eq",
        {"ARRAY": ordered},
        predicate("ARRAY", "eq", array("integer", list(reversed(ordered["values"])))),
    )
    members = [scalar("object", {"kind": "objects", "id": v}) for v in ("one", "two")]
    add(
        "set_reversed_eq",
        {"SET": array("object", members)},
        predicate("SET", "eq", array("object", list(reversed(members)))),
    )
    add("array_null_member_eq", {"ARRAY": ordered}, predicate("ARRAY", "eq", ordered))
    add(
        "array_null_versus_empty_eq",
        {"ARRAY": array("integer", [None])},
        predicate("ARRAY", "eq", array("integer", [])),
    )
    three = {"SCORE": scalar("integer", "3")}
    gt = predicate("SCORE", "gt", scalar("integer", "2"))
    member = predicate("SCORE", "in", values=[scalar("integer", "1"), scalar("integer", "3")])
    for kind in ("all", "any"):
        add(kind + "_expression", three, {"kind": kind, "filters": [gt, member]})
    add("in_expression", three, member)
    add("known_property_unassigned_type", {}, predicate("SCORE", "is_set"))
    invalid = {
        "unknown_property": predicate("UNKNOWN", "is_set"),
        "wrong_scalar_kind": predicate("SCORE", "eq", x),
        "in_mixed_kinds": predicate("SCORE", "in", values=[scalar("integer", "1"), x]),
        "text_order": predicate("TEXT", "lt", x),
        "numeric_contains": predicate("SCORE", "contains", scalar("integer", "1")),
        "array_order": predicate("ARRAY", "gt", ordered),
        "wrong_array_element_kind": predicate("ARRAY", "eq", array("text", [x])),
    }
    for name, expression in invalid.items():
        add(name, {}, expression)
    cases["unknown_sort_field"] = {
        "properties": {},
        "request": {"sort": [{"field": "property:UNKNOWN", "direction": "asc"}]},
    }
    return schema, cases, [*invalid, "unknown_sort_field"]


def ready_search(client, request):
    deadline = time.monotonic() + 120
    while True:
        status, page = client.request("POST", "/search", request)
        assert status == 200, (status, page)
        if page["page"]["index_status"] == "ready":
            return page
        assert time.monotonic() < deadline, "Native search projection never became ready"
        time.sleep(0.1)


def run(fixture, client, _size):
    data = prepare(fixture, client)
    schema, cases, invalid = inputs()
    settings = {
        "format": "openmis.governance-worker/1",
        "fixture_only": True,
        "core": fixture.broker_core,
        "action": {"kind": "search_evaluate", "schema": schema, "cases": cases},
    }
    path = fixture.ipc / "search-predicates.json"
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
        (fixture.root / "search-evaluation.stderr.log").write_text(result.stderr)
        raise ValueError("Rust search evaluator failed; private evidence retained")
    observed = json.loads(result.stdout)
    write_json(fixture.root / "rust-predicate-observations.json", observed)
    native_request = {
        "kinds": ["objects"],
        "filter": {
            "kind": "all",
            "filters": [
                {
                    "kind": "predicate",
                    "field": "id",
                    "operator": "eq",
                    "value": scalar("text", data["owner"]["id"]),
                },
                predicate("FORMS_SCORE", "gt", scalar("integer", "9007199254740992")),
            ],
        },
    }
    page = ready_search(client, native_request)
    assert [r["id"] for r in page["items"]] == [data["owner"]["id"]]
    invalid_http = {}
    for label, expression in {
        "unknown_property": predicate("SEARCH_UNKNOWN", "is_set"),
        "wrong_scalar_kind": predicate("FORMS_SCORE", "eq", scalar("text", "1")),
        "numeric_contains": predicate("FORMS_SCORE", "contains", scalar("integer", "1")),
    }.items():
        status, value = client.request("POST", "/search", {"filter": expression})
        assert status == 422, (status, value)
        invalid_http[label] = {"status": status, "code": value["code"]}
    return {
        "predicate_origin": observed["predicate_origin"],
        "predicates": {k: v for k, v in observed["cases"].items() if k not in invalid},
        "invalid": {k: observed["cases"][k] for k in invalid},
        "native_large_integer_query": {"request": native_request, "response": page},
        "invalid_public_requests": invalid_http,
    }
