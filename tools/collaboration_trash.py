"""Independent SQL supplement for records omitted by Java's getSamples in trash.

Java searchDeletions still establishes actual trash membership. Full property,
relationship and interval comparisons use native rows, explicitly labelled SQL.
Only the original synthetic FORMS_SPECIMEN values used by this case are supported.
"""

import json
from datetime import datetime

from collaboration_recovery import literal
from forms_readback import expected


def ordered(values):
    return sorted(values, key=lambda value: json.dumps(value, sort_keys=True))


def timestamp(value):
    return datetime.fromisoformat(value).isoformat() if value is not None else None


def comparison(native, actual):
    assert native == actual, (native, actual)
    return {
        "native_origin": "native-sql",
        "openmis_origin": "public-http",
        "native": native,
        "openmis": actual,
        "reason": "Java getSamples omits trashed samples; searchDeletions verifies membership separately",
    }


def interval(row, kind, **fields):
    return {
        "kind": kind,
        "from": timestamp(row["valid_from"]),
        "until": timestamp(row["valid_until"]),
        "actor_id": str(row["pers_id_author"]) if row["pers_id_author"] is not None else None,
        **fields,
    }


def compare(reference, record, entries, relations):
    rows = reference.rows(
        "openbis_prod",
        "SELECT s.id,s.perm_id,s.code,t.code AS type,s.del_id FROM samples_all s JOIN sample_types t ON t.id=s.saty_id WHERE s.perm_id="
        + literal(record["id"]),
    )
    assert len(rows) == 1 and rows[0]["type"] == "FORMS_SPECIMEN" and rows[0]["del_id"] is not None
    key = int(rows[0]["id"])
    props = reference.rows(
        "openbis_prod",
        f"""
        SELECT p.*,t.code,t.daty_id,v.code AS term,c.code AS vocabulary,s.perm_id AS reference
        FROM sample_properties p JOIN sample_type_property_types a ON a.id=p.stpt_id
        JOIN property_types t ON t.id=a.prty_id
        LEFT JOIN controlled_vocabulary_terms v ON v.id=p.cvte_id
        LEFT JOIN controlled_vocabularies c ON c.id=v.covo_id
        LEFT JOIN samples_all s ON s.id=p.samp_prop_id WHERE p.samp_id={key} ORDER BY p.id
    """,
    )
    assert {p["code"] for p in props} <= {
        "FORMS_SCORE",
        "FORMS_STAGE",
        "FORMS_NOTES",
        "FORMS_REFERENCE",
    }
    native_record = {
        "id": rows[0]["perm_id"],
        "code": rows[0]["code"],
        "type": rows[0]["type"],
        "properties": {
            p["code"]: p["value"]
            if p["value"] is not None
            else p["term"]
            if p["term"] is not None
            else p["reference"]
            for p in props
        },
    }
    closed = reference.rows(
        "openbis_prod",
        f"""
        SELECT h.*,t.code,h.valid_from_timestamp AS valid_from,h.valid_until_timestamp AS valid_until
        FROM sample_properties_history h JOIN sample_type_property_types a ON a.id=h.stpt_id
        JOIN property_types t ON t.id=a.prty_id WHERE h.samp_id={key} ORDER BY h.id
    """,
    )
    native_intervals = []
    for row in props:
        raw = row["value"]
        if row["term"] is not None:
            raw = row["term"] + " [" + row["vocabulary"] + "]"
        if row["reference"] is not None:
            raw = row["reference"]
        native_intervals.append(
            interval(
                dict(row, valid_from=row["modification_timestamp"], valid_until=None),
                "property",
                code=row["code"],
                value=raw,
            )
        )
    for row in closed:
        raw = (
            row["value"]
            if row["value"] is not None
            else row["vocabulary_term"]
            if row["vocabulary_term"] is not None
            else row["sample"]
        )
        native_intervals.append(interval(row, "property", code=row["code"], value=raw))
    edges = reference.rows(
        "openbis_prod",
        f"""
        SELECT h.*,h.valid_from_timestamp AS valid_from,h.valid_until_timestamp AS valid_until
        FROM sample_relationships_history h WHERE main_samp_id={key} ORDER BY id
    """,
    )
    for row in edges:
        native_intervals.append(
            interval(
                row,
                "relation",
                relation=row["relation_type"],
                related_id=row["entity_perm_id"],
                annotations=row["annotations"],
            )
        )
    actual_intervals = []
    for entry in entries:
        metadata = json.loads(entry["native_metadata"])
        state = metadata["state"]
        common = {
            "from": timestamp(metadata["valid_from"]),
            "until": timestamp(metadata["valid_until"]),
            "actor_id": entry["actor_id"],
        }
        if entry["action"] == "native_property_interval":
            value = state["value"]
            assert value["kind"] in ("native_text", "vocabulary_label", "object")
            actual_intervals.append(
                dict(
                    common,
                    kind="property",
                    code=state["code"],
                    value=value.get("id", value.get("value")),
                )
            )
        elif entry["action"] == "native_relationship_interval":
            assert state["redacted"] is False
            annotations = state["annotations_json"]
            actual_intervals.append(
                dict(
                    common,
                    kind="relation",
                    relation=state["relation"],
                    related_id=state["related_id"],
                    annotations=json.loads(annotations) if annotations is not None else None,
                )
            )
        else:
            raise AssertionError("Unexpected native interval in the trash fixture")
    visible = reference.rows(
        "openbis_prod",
        f"""
        SELECT p.perm_id AS parent,c.perm_id AS child FROM sample_relationships_all r
        JOIN samples_all p ON p.id=r.sample_id_parent JOIN samples_all c ON c.id=r.sample_id_child
        WHERE (p.id={key} OR c.id={key}) AND r.del_id IS NULL AND p.del_id IS NULL AND c.del_id IS NULL
    """,
    )
    native_relations = {
        "parents": sorted(r["parent"] for r in visible if r["child"] == record["id"]),
        "children": sorted(r["child"] for r in visible if r["parent"] == record["id"]),
    }
    return {
        "record": comparison(native_record, expected(record)),
        "relationships": comparison(native_relations, relations),
        "history": comparison(ordered(native_intervals), ordered(actual_intervals)),
    }
