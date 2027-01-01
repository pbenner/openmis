"""Both languages consume the same independently validated wire corpus."""

import json
from decimal import Decimal
from pathlib import Path

import pytest
from openmis import _model
from openmis._model import decode, encode, loads
from openmis.errors import ProtocolError
from openmis.models import UNSET, Entity, EntityPage, UpdateEntityRequest

CASES = json.loads((Path(__file__).parents[1] / "wire-cases.json").read_text())


@pytest.mark.parametrize("case", CASES, ids=lambda case: case["name"])
def test_shared_wire_values(case):
    text = json.dumps(case["value"], ensure_ascii=False)
    if case["valid"]:
        value = decode(case["schema"], text)
        assert loads(encode(case["schema"], value)) == loads(text)
    else:
        with pytest.raises(ProtocolError):
            decode(case["schema"], text)


def test_multivalue_references_remain_whole_and_preserve_shared_targets():
    def reference(identifier):
        return {"kind": "object", "value": {"kind": "objects", "id": identifier}}

    properties = {
        "PARTS": {
            "kind": "array",
            "element_kind": "object",
            "values": [reference("0"), reference("20260702-12345")],
        },
        "PRIMARY": reference("20260702-12345"),
        "LABELS": {
            "kind": "array",
            "element_kind": "text",
            "values": [{"kind": "text", "value": ""}, None],
        },
    }
    request = UpdateEntityRequest.from_json(json.dumps({"properties": properties}))
    assert loads(request.to_json()) == {"properties": properties}


def test_omission_null_and_empty_are_separate_and_never_rounded():
    value = UpdateEntityRequest.from_json(
        '{"description":null,"properties":{"SCORE":{"kind":"integer","value":"9007199254740993"},"NOTES":{"kind":"text","value":""}}}'
    )
    assert value.code is UNSET
    assert value.description is None
    assert "code" not in loads(value.to_json())
    assert loads(value.to_json())["properties"]["SCORE"]["value"] == "9007199254740993"
    assert loads(value.to_json())["properties"]["NOTES"]["value"] == ""
    raw = '{"number":1.00000000000000000001,"huge":9007199254740993}'
    result = decode("model-bundle.schema.json#/$defs/JsonValue", raw)
    assert result["number"] == Decimal("1.00000000000000000001")
    assert encode("model-bundle.schema.json#/$defs/JsonValue", result) == raw


@pytest.mark.parametrize(
    "text",
    ['{"description":"a","description":"b"}', '{"description":NaN}', '{"description":Infinity}'],
)
def test_ambiguous_or_non_json_values_fail(text):
    with pytest.raises(ProtocolError):
        UpdateEntityRequest.from_json(text)


def test_models_resolve_packaged_schemas_after_cwd_changes(tmp_path, monkeypatch):
    destination = tmp_path / "outside checkout 測定"
    destination.mkdir()
    monkeypatch.chdir(destination)
    assert UpdateEntityRequest(description="value").to_json() == '{"description":"value"}'


def test_page_decode_checks_embedded_json_once_per_record(monkeypatch):
    parsed = []

    def observe(text):
        parsed.append(text)
        return loads(text)

    monkeypatch.setattr(_model, "loads", observe)
    record = dict(kind="objects", code="A", revision="1", properties={}, lifecycle="active")
    items = [
        dict(record, id="1", metadata='{"n":1}'),
        dict(record, id="2", metadata='{"n":2}'),
    ]
    page = dict(items=items, page=dict(next_cursor=None, has_more=False))
    text = json.dumps(page)
    result = EntityPage.from_json(text)
    assert all(isinstance(item, Entity) for item in result.items)
    assert parsed == [text, '{"n":1}', '{"n":2}']

    items[1]["metadata"] = '{"n":2,"n":3}'
    with pytest.raises(ProtocolError):
        EntityPage.from_json(json.dumps(page))
    with pytest.raises(ProtocolError):
        encode(EntityPage._schema_ref, page)
