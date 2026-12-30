"""Controlled public record API for shared WASM checks; no native compatibility claim."""

import copy
import json
from urllib.parse import unquote

from test_browser import problem

STAMP = "2026-12-29T10:00:00Z"


def entity(kind, code, properties=None):
    return {
        "id": code,
        "kind": kind,
        "code": code,
        "revision": "record:1",
        "type_code": "QUALITY_SPECIMEN" if kind == "objects" else None,
        "placement": {"kind": "space", "parent_id": "LAB"} if kind != "spaces" else None,
        "properties": properties or {},
        "lifecycle": "active",
        "created": {"actor_id": "researcher", "at": STAMP},
        "modified": {"actor_id": "researcher", "at": STAMP},
    }


class RecordForms:
    def __init__(self):
        self.operations = [
            "list_relations",
            "create_relation",
            "list_entities",
            "get_entity",
            "create_entity",
            "update_entity",
            "list_entity_types",
            "get_entity_type",
            "get_property_definition",
            "list_vocabulary_terms",
        ]
        self.write_mode = "enabled"
        self.features = []
        self.records = {("spaces", "LAB"): entity("spaces", "LAB")}
        self.relations = []
        self.requests = []
        self.reads = []
        self.receipts = {}
        self.pending = False
        self.drop = False
        self.reject = None
        self.empty = False
        self.definitions = {}
        assignments = []
        for ordinal, (code, datatype, required) in enumerate(
            [
                ("QUALITY_SCORE", "INTEGER", True),
                ("NOTES", "MULTILINE_VARCHAR", False),
                ("EXACT_REAL", "REAL", False),
                ("RAW_JSON", "JSON", False),
                ("VALUES", "ARRAY_INTEGER", False),
                ("QUALITY_STAGE", "CONTROLLEDVOCABULARY", False),
                ("RELATED", "SAMPLE", False),
                ("GENERATED", "INTEGER", True),
            ],
            1,
        ):
            self.definitions[code] = {
                "code": code,
                "datatype": datatype,
                "label": code,
                "description": f"Help for {code}",
                "multivalued": False,
                "vocabulary_code": "QUALITY_STAGES" if code == "QUALITY_STAGE" else None,
                "reference_type_code": "QUALITY_SPECIMEN" if code == "RELATED" else None,
                "native_metadata": "{}",
            }
            assignments.append(
                {
                    "property_code": code,
                    "required": required,
                    "multivalued": False,
                    "label": "Measurement score · Größe 測定" if code == "QUALITY_SCORE" else code,
                    "description": f"Enter {code} precisely.",
                    "section": "Measurement",
                    "ordinal": str(ordinal),
                    "editable": code != "GENERATED",
                    "visible": True,
                    "native_metadata": json.dumps(
                        {"behavior": {"kind": "DYNAMIC_PROPERTY"} if code == "GENERATED" else None}
                    ),
                }
            )
        self.definition = {
            "kind": "objects",
            "code": "QUALITY_SPECIMEN",
            "revision": "type:1",
            "label": "Quality specimen",
            "ancestry": [],
            "assignments": assignments,
            "required_behaviors": [],
            "native_metadata": "{}",
        }

    def get(self, h, route):
        parts = [unquote(x) for x in route.split("/")]
        if parts[0] == "operations" and len(parts) == 2 and parts[1] in self.receipts:
            h.reply(200, self.receipts[parts[1]])
        elif parts[0] == "entities" and len(parts) == 4 and parts[3] == "relations":
            h.reply(
                200,
                {
                    "items": [
                        r
                        for r in self.relations
                        if any(
                            r[end]["kind"] == parts[1] and r[end]["id"] == parts[2]
                            for end in ["source", "target"]
                        )
                    ],
                    "page": {"next_cursor": None, "has_more": False},
                },
            )
        elif parts[0] == "entities" and len(parts) == 2:
            self.reads.append(route)
            h.reply(
                200,
                {
                    "items": [v for (k, _), v in self.records.items() if k == parts[1]],
                    "page": {"next_cursor": None, "has_more": False},
                },
            )
        elif parts[0] == "entities" and len(parts) == 3:
            value = self.records.get((parts[1], parts[2]))
            h.reply(200 if value else 404, value or problem(404, "not_found"))
        elif parts[0] == "types" and len(parts) == 2:
            h.reply(
                200,
                {
                    "items": [] if self.empty else [self.definition],
                    "page": {"next_cursor": None, "has_more": False},
                },
            )
        elif parts[0] == "types" and len(parts) == 3:
            h.reply(200, self.definition)
        elif parts[0] == "property-definitions" and len(parts) == 2:
            h.reply(200, self.definitions[parts[1]])
        elif parts == ["vocabularies", "QUALITY_STAGES", "terms"]:
            h.reply(
                200,
                {
                    "items": [
                        {
                            "code": "RECEIVED",
                            "vocabulary_code": "QUALITY_STAGES",
                            "label": "Received",
                        }
                    ],
                    "page": {"next_cursor": None, "has_more": False},
                },
            )
        else:
            return False
        return True

    def write(self, h, route, body):
        parts = [unquote(x) for x in route.split("/")]
        if parts == ["relations"]:
            return self.write_relation(h, body)
        if parts[0] != "entities":
            return False
        key = h.headers.get("Idempotency-Key")
        self.requests.append(
            {
                "key": key,
                "revision": h.headers.get("If-Match"),
                "body": copy.deepcopy(body),
                "route": route,
            }
        )
        if self.reject:
            value = problem(
                self.reject, "validation_failed" if self.reject == 422 else "revision_mismatch"
            )
            value["field_errors"] = [
                {
                    "path": "/properties/QUALITY_SCORE",
                    "code": "invalid_score",
                    "message": "Review the measurement score.",
                }
            ]
            h.reply(self.reject, value)
            return True
        if key in self.receipts:
            h.reply(202, self.receipts[key])
            return True
        updating = h.command == "PATCH"
        record = (
            copy.deepcopy(self.records[(parts[1], parts[2])])
            if updating
            else entity(parts[1], body["code"])
        )
        if updating:
            assert h.headers.get("If-Match") == f'"{record["revision"]}"'
        record.update({k: v for k, v in body.items() if k not in ("properties", "process_context")})
        record["properties"].update(body.get("properties", {}))
        record["revision"] = "record:2" if updating else "record:1"
        if parts[1] == "objects":
            record["properties"]["GENERATED"] = {"kind": "integer", "value": "99"}
        operation = {
            "id": key,
            "revision": "operation:1",
            "operation_id": "update_entity" if updating else "create_entity",
            "state": "queued" if self.pending else "completed",
            "accepted_at": STAMP,
            "updated_at": STAMP,
            "cancellable": self.pending,
        }
        if not self.pending:
            operation["result"] = {"kind": "entity", "value": record}
            self.records[(record["kind"], record["id"])] = record
        self.receipts[key] = operation
        self.last = (operation, record)
        if self.drop:
            self.drop = False
            h.close_connection = True
            h.connection.shutdown(2)
        else:
            h.reply(202, operation)
        return True

    def finish(self):
        operation, record = self.last
        operation.update(
            state="completed", cancellable=False, result={"kind": "entity", "value": record}
        )
        self.records[(record["kind"], record["id"])] = record

    def write_relation(self, h, body):
        key = h.headers.get("Idempotency-Key")
        self.requests.append({"key": key, "body": copy.deepcopy(body), "route": "relations"})
        if key in self.receipts:
            h.reply(202, self.receipts[key])
            return True
        assert (body["source"]["kind"], body["source"]["id"]) in self.records
        assert (body["target"]["kind"], body["target"]["id"]) in self.records
        relation = {
            **copy.deepcopy(body),
            "id": f"relation-{len(self.relations) + 1}",
            "revision": "relation:1",
        }
        self.relations.append(relation)
        if body["kind"] == "semantic_reference":
            self.records[(body["source"]["kind"], body["source"]["id"])]["properties"][
                body["property_code"]
            ] = {"kind": "object", "value": body["target"]}
        operation = {
            "id": key,
            "revision": "operation:1",
            "operation_id": "create_relation",
            "state": "completed",
            "accepted_at": STAMP,
            "updated_at": STAMP,
            "cancellable": False,
            "result": {"kind": "relation", "value": relation},
        }
        self.receipts[key] = operation
        h.reply(202, operation)
        return True
