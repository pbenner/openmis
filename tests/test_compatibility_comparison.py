import importlib
from copy import deepcopy
from pathlib import Path

import pytest


@pytest.fixture
def comparison(monkeypatch):
    monkeypatch.syspath_prepend(str(Path(__file__).resolve().parents[1] / "tools"))
    return importlib.import_module("compatibility_comparison")


def test_native_graph_resolves_only_object_positions_and_rejects_duplicate_ids(comparison):
    graph = comparison.Graph({"entry": {"@id": 7, "value": "native"}, "numeric_property": 7})
    assert graph.object(7)["value"] == "native"
    assert comparison.native_scalar("INTEGER", 7) == "7"
    with pytest.raises(ValueError, match="Duplicate"):
        comparison.Graph([{"@id": 7}, {"@id": 7}])
    with pytest.raises(KeyError):
        graph.object(8)


def test_numeric_and_timestamp_projection_preserves_meaning_at_api_precision(comparison):
    assert comparison.native_scalar("INTEGER", "9007199254740993") == "9007199254740993"
    assert comparison.native_scalar("REAL", "1.25E3") == "1250"
    assert comparison.milliseconds("2026-01-01T01:00:00.123999+01:00") == comparison.milliseconds(
        "2026-01-01T00:00:00.123Z"
    )
    assert comparison.milliseconds("1969-12-31T23:59:59.999999Z") == -1
    native = comparison.native_scalar("JSON", '{"n":9007199254740993,"x":0.1234567890123456789}')
    changed = comparison.native_scalar("JSON", '{"n":9007199254740992,"x":0.1234567890123456789}')
    assert native != changed


def test_json_evidence_serializes_without_rounding_or_confusing_numbers_and_strings(comparison):
    import json

    value = '{"x":0.123456789012345678901234567890123,"n":9007199254740993}'
    native = comparison.native_scalar("JSON", value)
    canonical = comparison.canonical_scalar({"kind": "json", "value": value})
    assert native == canonical
    assert json.loads(json.dumps({"native": native, "openmis": canonical}))["native"] == native
    changed = value.replace("0123,", "0124,")
    assert changed != value
    assert native != comparison.native_scalar("JSON", changed)
    assert comparison.native_scalar("JSON", "1.0") == comparison.native_scalar("JSON", "1")
    assert comparison.native_scalar("JSON", "1") != comparison.native_scalar("JSON", '"1"')


def test_native_timestamp_array_history_accepts_both_observed_wire_formats(comparison):
    assert comparison.native_timestamp("2026-01-02 03:04:05 +0000") == comparison.native_timestamp(
        "2026-01-02 03:04:05+00"
    )
    assert comparison.native_timestamp("2026-01-02 03:04:05.123456+00").endswith("05.123456+00:00")
    with pytest.raises(ValueError, match="timezone"):
        comparison.native_timestamp("2026-01-02 03:04:05")


def test_null_empty_absent_and_ordered_arrays_remain_distinct(comparison):
    definitions = {
        "text": {"dataType": "VARCHAR", "multiValue": False},
        "array": {"dataType": "ARRAY_INTEGER", "multiValue": False},
    }
    native, canonical = comparison.properties(
        {"text": "", "array": [1, 2]},
        {
            "text": {"kind": "text", "value": ""},
            "array": {
                "kind": "array",
                "values": [{"kind": "integer", "value": "2"}, {"kind": "integer", "value": "1"}],
            },
        },
        definitions,
    )
    assert native != canonical
    empty, null = comparison.properties({"text": ""}, {"text": {"kind": "null"}}, definitions)
    assert empty != null
    absent, null = comparison.properties({}, {"text": {"kind": "null"}}, definitions)
    assert absent != null


def test_unordered_multireferences_compare_as_multisets(comparison):
    definition = {"ref": {"dataType": "SAMPLE", "multiValue": True}}
    value = {
        "ref": {
            "kind": "array",
            "values": [
                {"kind": "object", "value": {"id": "b"}},
                {"kind": "object", "value": {"id": "a"}},
            ],
        }
    }
    native, canonical = comparison.properties({"ref": ["a", "b"]}, value, definition)
    assert native == canonical
    duplicate, canonical = comparison.properties({"ref": ["a", "b", "b"]}, value, definition)
    assert duplicate != canonical


def test_native_empty_and_null_array_elements_are_distinct(comparison):
    definitions = {"p": {"dataType": "ARRAY_STRING", "multiValue": False}}
    a, b = comparison.properties(
        {"p": ["", None]},
        {
            "p": {
                "kind": "array",
                "element_kind": "text",
                "values": [{"kind": "text", "value": ""}, None],
            }
        },
        definitions,
    )
    assert a == b
    b["p"].reverse()
    assert a != b


def test_history_comparison_detects_missing_and_duplicate_intervals(comparison):
    import json

    history = importlib.import_module("compatibility_history_comparison").history
    entry = {
        "@type": "as.dto.history.PropertyHistoryEntry",
        "validFrom": 0,
        "validTo": 1000,
        "author": {"userId": "alice"},
        "propertyName": "P",
        "propertyValue": "old",
    }
    native = {
        "person_ids": [{"id": 1, "user_id": "alice"}],
        "definitions": {"properties": {"P": {"code": "P", "dataType": "VARCHAR"}}},
        "records": {"objects": {"o": {"history": [entry, deepcopy(entry)]}}},
    }
    metadata = {
        "state": {
            "code": "P",
            "datatype": "VARCHAR",
            "value": {"kind": "native_text", "value": "old"},
        },
        "valid_from": "1970-01-01T00:00:00Z",
        "valid_until": "1970-01-01T00:00:01Z",
    }
    adapter_entry = {
        "action": "native_property_interval",
        "actor_id": "1",
        "native_metadata": json.dumps(metadata),
    }
    adapter = {"history": {"objects:o": [adapter_entry]}}
    result = history(native, adapter)["objects:o"]
    assert result["native"] != result["openmis"]
    adapter["history"]["objects:o"].append(deepcopy(adapter_entry))
    result = history(native, adapter)["objects:o"]
    assert result["native"] == result["openmis"]
    adapter["history"]["objects:o"][0]["actor_id"] = "unknown"
    with pytest.raises(KeyError):
        history(native, adapter)


@pytest.mark.parametrize("field,value", [("bytes", [1, 3]), ("sha256", "changed"), ("size", 3)])
def test_file_comparison_detects_content_and_length_changes(comparison, field, value):
    compare_files = importlib.import_module("compatibility_file_oracle").compare_files
    file = {"path": "ü.bin", "directory": False, "size": 2, "bytes": [1, 2], "sha256": "digest"}
    native = {"d": {"availability": "available", "items": [file], "root_listing": "implicit"}}
    adapter = deepcopy(native)
    adapter["d"]["items"].append({"path": "", "directory": True, "size": 0})
    result = compare_files(native, adapter)
    assert result["native"] == result["openmis"]
    adapter["d"]["items"][0][field] = value
    result = compare_files(native, adapter)
    assert result["native"] != result["openmis"]


def purged_sample_history():
    import json

    row = {
        "id": "history1:experiment_relationships_history:12",
        "owner_id": "collection-1",
        "related_id": "purged-1",
        "relation": "OWNER",
        "actor_id": "1",
        "valid_from": "1970-01-01T00:00:00.000123Z",
        "valid_until": "1970-01-01T00:00:01.000456Z",
    }
    entry = {
        "id": row["id"],
        "action": "native_relationship_interval",
        "actor_id": "1",
        "native_metadata": json.dumps(
            {
                "source_table": "experiment_relationships_history",
                "valid_from": row["valid_from"],
                "valid_until": row["valid_until"],
                "state": {
                    "relation": "OWNER",
                    "native_kind": "SAMPLE",
                    "related_id": "purged-1",
                    "redacted": False,
                },
            }
        ),
    }
    native = {
        "person_ids": [{"id": 1, "user_id": "alice"}],
        "definitions": {"properties": {}},
        "records": {"collections": {"collection-1": {"history": []}}},
        "purged_sample_history": [row],
    }
    return native, {"history": {"collections:collection-1": [entry]}}


def test_purged_history_uses_exact_sql_evidence_and_retains_the_entry(comparison):
    history = importlib.import_module("compatibility_history_comparison").history
    native, adapter = purged_sample_history()
    result = history(native, adapter)["collections:collection-1"]
    assert result["native"] == result["openmis"] == []
    retained = result["native_api_omissions_retained_by_openmis"]
    assert len(retained) == 1
    assert retained[0]["entry"] == adapter["history"]["collections:collection-1"][0]
    assert retained[0]["native_sql"] == native["purged_sample_history"][0]
    # An absent API record alone must never justify excluding stored history.
    native.pop("purged_sample_history")
    result = history(native, adapter)["collections:collection-1"]
    assert result["native"] != result["openmis"]


@pytest.mark.parametrize("corruption", ["missing", "duplicate", "actor", "microsecond", "related"])
def test_purged_history_does_not_hide_loss_duplicates_or_changed_values(comparison, corruption):
    import json

    history = importlib.import_module("compatibility_history_comparison").history
    native, adapter = purged_sample_history()
    entries = adapter["history"]["collections:collection-1"]
    if corruption == "missing":
        entries.clear()
    elif corruption == "duplicate":
        entries.append(deepcopy(entries[0]))
    elif corruption == "actor":
        entries[0]["actor_id"] = None
    else:
        metadata = json.loads(entries[0]["native_metadata"])
        if corruption == "microsecond":
            metadata["valid_from"] = "1970-01-01T00:00:00.000124Z"
        else:
            metadata["state"]["related_id"] = "different"
        entries[0]["native_metadata"] = json.dumps(metadata)
    with pytest.raises(ValueError, match="purged history"):
        history(native, adapter)
