"""Independent common-field projections of native API and OpenMIS observations.

Native API timestamps expose milliseconds, while OpenMIS preserves microseconds.
Only the differential projection rounds to that native API precision. Full stored
values still require the separate native before/after preservation checks.
"""

import json
from datetime import datetime
from decimal import Decimal


class Graph:
    """Resolve DTO references only at object positions, never numeric property values."""

    def __init__(self, value):
        self.nodes = {}

        def visit(item):
            if isinstance(item, dict):
                if "@id" in item:
                    key = item["@id"]
                    if key in self.nodes:
                        raise ValueError("Duplicate native DTO identity")
                    self.nodes[key] = item
                for child in item.values():
                    visit(child)
            elif isinstance(item, list):
                for child in item:
                    visit(child)

        visit(value)

    def object(self, value):
        if type(value) is int:
            value = self.nodes[value]
        if value is not None and not isinstance(value, dict):
            raise ValueError("Expected a native DTO object")
        return value

    def identity(self, value):
        node = self.object(value)
        if node is None:
            return None
        return self.object(node["permId"])["permId"]


def milliseconds(value):
    if value is None:
        return None
    time = datetime.fromisoformat(value.replace("Z", "+00:00"))
    seconds = time.replace(microsecond=0).timestamp()
    return int(seconds) * 1000 + time.microsecond // 1000


def native_timestamp(value):
    # Current API values use the Java display format; closed ARRAY_TIMESTAMP
    # history intervals retain PostgreSQL's timestamp text, including fractions.
    try:
        parsed = datetime.strptime(value, "%Y-%m-%d %H:%M:%S %z")
    except ValueError:
        parsed = datetime.fromisoformat(value)
    if parsed.tzinfo is None:
        raise ValueError("Native timestamp is missing its timezone")
    return parsed.isoformat()


def number(value):
    # Decimal.normalize() uses the process precision and can round long JSON
    # numbers. Formatting the exact coefficient does not perform arithmetic.
    decimal = Decimal(str(value))
    if not decimal.is_finite():
        raise ValueError("Non-finite native number")
    if decimal.is_zero():
        return "0"
    text = format(decimal, "f")
    return text.rstrip("0").rstrip(".") if "." in text else text


def canonical_json(text):
    """Keep JSON as canonical text, preserving numeric precision and JSON types."""

    def encode(value):
        if isinstance(value, Decimal):
            return number(value)
        if isinstance(value, list):
            return "[" + ",".join(encode(item) for item in value) + "]"
        if isinstance(value, dict):
            return (
                "{"
                + ",".join(json.dumps(key) + ":" + encode(value[key]) for key in sorted(value))
                + "}"
            )
        return json.dumps(value, ensure_ascii=False, allow_nan=False)

    return encode(json.loads(text, parse_float=Decimal, parse_int=Decimal))


def native_scalar(datatype, value):
    if value is None:
        return None
    if datatype == "INTEGER":
        return str(int(value))
    if datatype == "REAL":
        return number(value)
    if datatype == "BOOLEAN":
        if value not in ("true", "false"):
            raise ValueError("Unexpected native boolean")
        return value == "true"
    if datatype == "TIMESTAMP":
        return native_timestamp(value)
    if datatype == "JSON":
        return canonical_json(value)
    return value


def canonical_scalar(value):
    if value is None:
        return None
    kind = value["kind"]
    if kind == "null":
        return None
    value = value["value"]
    if kind == "real":
        return number(value)
    if kind == "timestamp":
        return datetime.fromisoformat(value.replace("Z", "+00:00")).isoformat()
    if kind == "json":
        return canonical_json(value)
    if kind == "object":
        return value["id"]
    if kind == "vocabulary":
        return value["term_code"]
    return value


def properties(native, canonical, definitions):
    """Normalize declared unordered multiplicities; keep ordered arrays unchanged."""
    expected, actual = {}, {}
    for code, value in native.items():
        definition = definitions[code]
        datatype = definition["dataType"]
        if datatype.startswith("ARRAY_"):
            element = {"ARRAY_STRING": "VARCHAR"}.get(datatype, datatype.removeprefix("ARRAY_"))
            expected[code] = [native_scalar(element, x) for x in value]
        elif definition["multiValue"]:
            expected[code] = sorted(native_scalar(datatype, x) for x in value)
        else:
            expected[code] = native_scalar(datatype, value)
    for code, value in canonical.items():
        definition = definitions[code]
        if value["kind"] == "array":
            actual[code] = [canonical_scalar(x) for x in value["values"]]
            if definition["multiValue"] and not definition["dataType"].startswith("ARRAY_"):
                actual[code].sort()
        else:
            actual[code] = canonical_scalar(value)
    return expected, actual


def placement(graph, kind, value):
    candidates = {
        "spaces": [],
        "projects": [("space", "space")],
        "collections": [("project", "project")],
        "objects": [("experiment", "collection"), ("project", "project"), ("space", "space")],
        "datasets": [("sample", "object"), ("experiment", "collection")],
    }[kind]
    for field, label in candidates:
        if value[field] is not None:
            return {"kind": label, "parent_id": graph.identity(value[field])}
    return {"kind": "shared"} if kind == "objects" else None


def records(native, adapter):
    definition_graph = Graph(native["definitions"]["properties"])
    definitions = {
        code: definition_graph.object(v) for code, v in native["definitions"]["properties"].items()
    }
    identities = {str(p["id"]): p["user_id"] for p in native["person_ids"]}
    comparisons = {}
    for kind, values in native["records"].items():
        graph = Graph(values)
        expected, actual = {}, {}
        mapped = {e["id"]: e for e in adapter["records"][kind]}
        if set(mapped) != set(values):
            raise ValueError(f"Native and OpenMIS identities differ: {kind}")
        for identity, raw in values.items():
            value = graph.object(raw)
            current = mapped[identity]
            native_properties, canonical_properties = properties(
                value.get("properties", {}), current["properties"], definitions
            )
            native_type = graph.object(value.get("type"))
            expected[identity] = {
                "id": graph.identity(value),
                "code": value["code"],
                "description": value.get("description"),
                "type_code": native_type["code"] if native_type else None,
                "placement": placement(graph, kind, value),
                "properties": native_properties,
                "metadata": value.get("metaData", {}),
            }
            actual[identity] = {
                "id": current["id"],
                "code": current["code"],
                "description": current.get("description"),
                "type_code": current.get("type_code"),
                "placement": current.get("placement"),
                "properties": canonical_properties,
                "metadata": json.loads(current.get("metadata", "{}")),
            }
            for native_field, public_field in [
                ("registrationDate", "created"),
                ("modificationDate", "modified"),
            ]:
                if public_field not in current:
                    continue
                author = graph.object(
                    value.get("registrator" if public_field == "created" else "modifier")
                )
                expected[identity][public_field] = {
                    "at_ms": value[native_field],
                    "actor": author["userId"] if author else None,
                }
                actor = current[public_field]["actor_id"]
                actual[identity][public_field] = {
                    "at_ms": milliseconds(current[public_field]["at"]),
                    "actor": identities[actor] if actor is not None else None,
                }
        comparisons[kind] = {
            "native_origin": "native-api",
            "openmis_origin": "rust-adapter",
            "native": expected,
            "openmis": actual,
        }
    return comparisons


def relations(native, adapter):
    """Compare semantic references and provenance, preserving relation direction."""
    definitions = Graph(native["definitions"]["properties"])
    properties_by_code = {
        v["code"]: v
        for raw in native["definitions"]["properties"].values()
        for v in [definitions.object(raw)]
    }
    expected, actual = set(), set()
    for kind in ("collections", "objects", "datasets"):
        graph = Graph(native["records"][kind])
        for identity, raw in native["records"][kind].items():
            value = graph.object(raw)
            for parent in value.get("parents") or []:
                expected.add(("parent_child", kind, graph.identity(parent), kind, identity, None))
            for code, prop in value.get("properties", {}).items():
                definition = properties_by_code[code]
                if definition["dataType"] == "SAMPLE":
                    for target in prop if definition["multiValue"] else [prop]:
                        if target is not None:
                            expected.add(
                                ("semantic_reference", kind, identity, "objects", target, code)
                            )
    for values in adapter["relations"].values():
        for value in values:
            actual.add(
                (
                    value["kind"],
                    value["source"]["kind"],
                    value["source"]["id"],
                    value["target"]["kind"],
                    value["target"]["id"],
                    value.get("property_code"),
                )
            )

    def key(value):
        return json.dumps(value)

    return {
        "native": sorted(expected, key=key),
        "openmis": sorted(actual, key=key),
        "native_origin": "native-api",
        "openmis_origin": "rust-adapter",
    }
