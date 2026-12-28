"""Compare native API history intervals without inventing operation-level events."""

import json
from datetime import datetime

from compatibility_comparison import Graph, milliseconds, native_scalar


def ordered(values):
    # Lists, not sets: duplicate or missing intervals must fail comparison.
    return sorted(values, key=lambda value: json.dumps(value, sort_keys=True, default=str))


def property_value(datatype, value, *, canonical=False):
    if canonical:
        kind = value["kind"]
        if kind == "object":
            return value["id"]
        if kind == "native_array":
            value = value["values"]
        else:
            value = value["value"]
    elif datatype.startswith("ARRAY_"):
        value = json.loads(value)
    if datatype.startswith("ARRAY_"):
        element = {"ARRAY_STRING": "VARCHAR"}.get(datatype, datatype.removeprefix("ARRAY_"))
        if canonical and element == "TIMESTAMP":
            from datetime import datetime

            return [
                datetime.fromisoformat(x.replace("Z", "+00:00")).isoformat()
                if x is not None
                else None
                for x in value
            ]
        return [native_scalar(element, x) for x in value]
    return native_scalar(datatype, value)


COPY_FIELDS = {
    "externalCode": "external_code",
    "path": "path",
    "gitCommitHash": "git_commit_hash",
    "gitRepositoryId": "git_repository_id",
    "externalDmsId": "external_management_id",
    "externalDmsCode": "external_management_code",
    "externalDmsLabel": "external_management_label",
    "externalDmsAddress": "external_management_address",
}


def adapter_interval(entry, identities):
    """Project one complete Rust interval at the native API's time precision."""
    metadata = json.loads(entry["native_metadata"])
    state = metadata["state"]
    item = {
        "from_ms": milliseconds(metadata["valid_from"]),
        "until_ms": milliseconds(metadata["valid_until"]),
        "actor": identities[entry["actor_id"]] if entry["actor_id"] is not None else None,
    }
    if entry["action"] == "native_property_interval":
        item.update(
            kind="property",
            code=state["code"],
            value=property_value(state["datatype"], state["value"], canonical=True),
        )
    elif entry["action"] == "native_relationship_interval":
        if state["redacted"]:
            raise ValueError("An administrator history comparison must not contain redaction")
        if (
            state["native_kind"] is None
            and state["related_id"] is None
            and state["relation"] == "OWNED"
        ):
            return None
        # The database stores the subject's role; the API names its relative.
        relation = {
            "PARENT": "CHILD",
            "CHILD": "PARENT",
            "CONTAINER": "COMPONENT",
            "CONTAINED": "CONTAINER",
            "COMPONENT": "CONTAINER",
        }.get(state["relation"], state["relation"])
        if relation in ("OWNED", "OWNER"):
            relation = state["native_kind"].replace(" ", "_")
        item.update(kind="relation", relation=relation, related_id=state["related_id"])
    elif entry["action"] == "native_content_copy_interval":
        item.update(
            kind="content_copy",
            **{field: state[mapped] for field, mapped in COPY_FIELDS.items()},
        )
    else:
        raise ValueError(f"Uncompared adapter history kind: {entry['action']}")
    return item


def history(native, adapter):
    definitions = Graph(native["definitions"]["properties"])
    types = {
        v["code"]: v["dataType"]
        for raw in native["definitions"]["properties"].values()
        for v in [definitions.object(raw)]
    }
    identities = {str(p["id"]): p["user_id"] for p in native["person_ids"]}
    comparisons = {}
    purged = {row["id"]: row for row in native.get("purged_sample_history", [])}
    if len(purged) != len(native.get("purged_sample_history", [])):
        raise ValueError("Duplicate independent purged history evidence")
    used_purged = set()
    for kind, values in native["records"].items():
        graph = Graph(values)
        for identity, raw in values.items():
            key = f"{kind}:{identity}"
            expected, actual, api_omissions = [], [], []
            for entry in graph.object(raw).get("history") or []:
                entry = graph.object(entry)
                author = graph.object(entry["author"])
                item = {
                    "from_ms": entry["validFrom"],
                    "until_ms": entry["validTo"],
                    "actor": author["userId"] if author else None,
                }
                entry_type = entry["@type"].rsplit(".", 1)[-1]
                if entry_type == "PropertyHistoryEntry":
                    code = entry["propertyName"]
                    item.update(
                        kind="property",
                        code=code,
                        value=property_value(types[code], entry["propertyValue"]),
                    )
                elif entry_type == "RelationHistoryEntry":
                    related = graph.object(entry["relatedObjectId"])
                    item.update(
                        kind="relation",
                        relation=entry["relationType"],
                        related_id=related["permId"],
                    )
                elif entry_type == "ContentCopyHistoryEntry":
                    item.update(
                        kind="content_copy",
                        **{
                            field: str(entry[field]) if field == "externalDmsId" else entry[field]
                            for field in COPY_FIELDS
                        },
                    )
                else:
                    raise ValueError(f"Uncompared native history kind: {entry_type}")
                expected.append(item)
            for entry in adapter["history"][key]:
                metadata = json.loads(entry["native_metadata"])
                state = metadata["state"]
                if entry.get("id") in purged:
                    row = purged[entry["id"]]
                    if (
                        entry["id"] in used_purged
                        or kind != "collections"
                        or identity != row["owner_id"]
                        or entry["action"] != "native_relationship_interval"
                        or entry["actor_id"] != row["actor_id"]
                        or metadata["source_table"] != "experiment_relationships_history"
                        or state["native_kind"] != "SAMPLE"
                        or state["related_id"] != row["related_id"]
                        or state["relation"] != row["relation"]
                        or state["redacted"]
                        or not row["valid_until"]
                        or any(
                            datetime.fromisoformat(metadata[field])
                            != datetime.fromisoformat(row[field])
                            for field in ("valid_from", "valid_until")
                        )
                    ):
                        raise ValueError("Changed or duplicated purged history interval")
                    used_purged.add(entry["id"])
                    api_omissions.append(
                        {
                            "reason": "native_api_omits_purged_sample_interval",
                            "entry": entry,
                            "native_sql": row,
                        }
                    )
                    continue
                item = adapter_interval(entry, identities)
                if item is None:
                    api_omissions.append(
                        {"reason": "native_api_omits_shared_placement_interval", "entry": entry}
                    )
                    continue
                actual.append(item)
            comparisons[key] = {
                "native": ordered(expected),
                "openmis": ordered(actual),
                "native_api_omissions_retained_by_openmis": api_omissions,
            }
    if used_purged != purged.keys():
        raise ValueError("Missing purged history interval in the adapter observation")
    return comparisons
