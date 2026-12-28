"""Assemble comparisons from independently measured native and Rust observations."""

import json

from compatibility_comparison import Graph, records, relations
from compatibility_definition_comparison import definitions
from compatibility_file_oracle import compare_files
from compatibility_history_comparison import history


def pair(native, openmis):
    return {
        "native_origin": "native-api",
        "openmis_origin": "rust-adapter",
        "native": native,
        "openmis": openmis,
    }


def read_comparisons(native, adapter):
    groups = records(native, adapter)
    for field in ("placement", "properties"):
        sides = []
        for side in ("native", "openmis"):
            sides.append(
                {
                    f"{kind}:{identity}": value[field]
                    for kind, group in groups.items()
                    for identity, value in group[side].items()
                }
            )
        # Use a separate mapping: groups is extended after traversing its records.
        if field == "placement":
            placements = pair(*sides)
        else:
            properties = pair(*sides)
    intervals = history(native, adapter)
    common_history = pair(
        *({key: value[side] for key, value in intervals.items()} for side in ("native", "openmis"))
    )
    common_history["native_api_omissions_retained_by_openmis"] = {
        key: value["native_api_omissions_retained_by_openmis"]
        for key, value in intervals.items()
        if value["native_api_omissions_retained_by_openmis"]
    }
    files = compare_files(native["files"], adapter["files"])
    availability = pair(
        *(
            {key: value["availability"] for key, value in files[side].items()}
            for side in ("native", "openmis")
        )
    )
    groups.update(
        placements=placements,
        properties=properties,
        definitions=definitions(native, adapter),
        relations=relations(native, adapter),
        history=common_history,
        file_content=files,
        file_availability=availability,
    )
    for name, group in groups.items():
        if not group["native"] or group["native"] != group["openmis"]:
            raise ValueError(f"Native differential comparison failed: {name}")
    return groups


def coverage(native, adapter, groups):
    graph = Graph(native["definitions"]["properties"])
    types = {
        code: graph.object(value)["dataType"]
        for code, value in native["definitions"]["properties"].items()
    }
    labels = {
        "VARCHAR": "text",
        "MULTILINE_VARCHAR": "multiline_text",
        "INTEGER": "integer",
        "REAL": "real",
        "BOOLEAN": "boolean",
        "DATE": "date",
        "TIMESTAMP": "timestamp",
        "HYPERLINK": "hyperlink",
        "XML": "xml",
        "JSON": "json",
        "CONTROLLEDVOCABULARY": "vocabulary",
        "SAMPLE": "object",
    }
    values, placements, array_types = {}, {}, {}
    for kind in native["records"]:
        for identity, item in groups[kind]["native"].items():
            actual = groups[kind]["openmis"][identity]
            for code, value in item["properties"].items():
                datatype = types[code]
                case = {
                    "record": f"{kind}:{identity}",
                    "property": code,
                    "native": value,
                    "openmis": actual["properties"][code],
                }
                if datatype.startswith("ARRAY_"):
                    values.setdefault("array", case)
                    array_types.setdefault(datatype, case)
                    for index, element in enumerate(value):
                        if element is None or element == "":
                            values.setdefault(
                                "null" if element is None else "empty",
                                dict(
                                    case,
                                    element_index=index,
                                    native=element,
                                    openmis=actual["properties"][code][index],
                                ),
                            )
                else:
                    values.setdefault(labels[datatype], case)
            if item["placement"]:
                placement = item["placement"]["kind"]
                placements.setdefault(
                    placement, pair({identity: item["placement"]}, {identity: actual["placement"]})
                )
    graph = Graph(native["records"]["objects"])
    components = {
        identity: graph.identity(graph.object(value).get("container"))
        for identity, value in native["records"]["objects"].items()
        if graph.object(value).get("container") is not None
    }
    actual = {
        value["id"]: json.loads(value["native_metadata"])["container"]
        for value in adapter["records"]["objects"]
        if json.loads(value["native_metadata"])["container"] is not None
    }
    placements["component"] = pair(components, actual)
    required = set(labels.values()) | {"array", "null", "empty"}
    if values.keys() != required or len(array_types) != 4:
        raise ValueError("Read fixture lacks required scalar/nullable/array value coverage")
    for key in ("shared", "space", "project", "collection", "component"):
        item = placements.get(key, {})
        if not item.get("native") or item["native"] != item["openmis"]:
            raise ValueError(f"Read fixture lacks verified placement: {key}")
    return {"value_cases": values, "placement_cases": placements, "array_types": array_types}
