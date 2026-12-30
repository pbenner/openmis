"""Controlled file API for WASM interaction checks; no native compatibility claim."""

import copy
from urllib.parse import parse_qs, unquote, urlsplit

from browser_record_forms import STAMP, RecordForms, entity
from test_browser import problem


def reference(identifier="OWNER"):
    return {"kind": "objects", "id": identifier}


def file(identifier, name, directory=False, parent=None):
    return {
        "id": identifier,
        "revision": "file:1",
        "owner": reference(),
        "parent_id": parent,
        "name": name,
        "logical_path": name,
        "kind": "directory" if directory else "file",
        "version": "content:1",
        "size_bytes": "0" if directory else "17",
        "state": "active",
        "modified": {"actor_id": None, "at": STAMP},
    }


class Files(RecordForms):
    def __init__(self):
        super().__init__()
        self.operations += [
            "list_dataset_files",
            "list_entity_files",
            "get_entity_file",
            "list_history",
            "create_directory",
            "update_entity_file",
            "move_entity_file",
            "copy_entity_file",
            "trash_entity_file",
            "restore_entity_file",
            "purge_entity_file",
            "list_snapshots",
            "get_snapshot",
            "list_snapshot_entries",
            "create_snapshot",
            "delete_snapshot",
        ]
        for identifier in ["OWNER", "OTHER"]:
            self.records[("objects", identifier)] = entity("objects", identifier)
        for identifier in [
            "AVAILABLE",
            "ARCHIVED",
            "MISSING",
            "EXTERNAL",
            "CONTAINER",
            "UNINDEXED",
        ]:
            self.records[("datasets", identifier)] = entity("datasets", identifier)
        self.files = {
            f["id"]: f
            for f in [
                file("one", "measurements ü.txt"),
                file("folder", "Folder", True),
                file("nested", "inside.txt", parent="folder"),
            ]
        }
        self.snapshots = {}
        self.entries = {}
        self.version = 1
        self.reject_file = None
        self.pending_file = None
        self.history_empty = False
        self.page_size = 25
        self.fail_listing = False

    @property
    def owner_revision(self):
        return f"owner:{self.version}"

    @staticmethod
    def page(items, cursor=None):
        return {
            "items": copy.deepcopy(items),
            "page": {"has_more": cursor is not None, "next_cursor": cursor},
        }

    def paged(self, items, query):
        offset = int(query.get("cursor", ["page:0"])[0].split(":")[1])
        end = offset + self.page_size
        return self.page(items[offset:end], f"page:{end}" if end < len(items) else None)

    def get(self, h, route):
        parts = [unquote(x) for x in route.split("/")]
        query = parse_qs(urlsplit(h.path).query)
        if parts[0] == "entities" and len(parts) == 4 and parts[3] == "files":
            if self.fail_listing:
                h.reply(503, problem(503, "native_read_unavailable"))
                return True
            owner = {"kind": parts[1], "id": parts[2]}
            parent = query.get("parent_id", [None])[0]
            status = query.get("state", ["active"])[0]
            items = [
                f
                for f in self.files.values()
                if f["owner"] == owner and f["parent_id"] == parent and f["state"] == status
            ]
            h.reply(200, self.paged(items, query), {"ETag": f'"{self.owner_revision}"'})
        elif parts[0] == "entities" and len(parts) == 4 and parts[3] == "snapshots":
            h.reply(
                200,
                self.page(
                    [
                        s
                        for s in self.snapshots.values()
                        if s["owner"] == {"kind": parts[1], "id": parts[2]}
                    ]
                ),
            )
        elif parts[0] == "entities" and len(parts) == 4 and parts[3] == "history":
            h.reply(
                200,
                self.page(
                    []
                    if self.history_empty
                    else [
                        {
                            "id": "history-one",
                            "entity": {"kind": parts[1], "id": parts[2]},
                            "actor_id": "researcher",
                            "at": STAMP,
                            "action": "Property changed",
                            "changes": [
                                {
                                    "path": "SCORE",
                                    "before": None,
                                    "after": {"kind": "integer", "value": "9007199254740993"},
                                }
                            ],
                        }
                    ]
                ),
            )
        elif parts[0] == "entity-files" and len(parts) == 2:
            value = self.files.get(parts[1])
            h.reply(200 if value else 404, value or problem(404, "not_found"))
        elif parts[0] == "snapshots" and len(parts) in (2, 3):
            snapshot = self.snapshots.get(parts[1])
            if not snapshot:
                h.reply(404, problem(404, "not_found"))
            elif len(parts) == 2:
                h.reply(200, snapshot)
            else:
                h.reply(200, self.paged(self.entries[parts[1]], query))
        elif parts[0] == "datasets" and len(parts) == 3 and parts[2] == "files":
            dataset = parts[1]
            availability = {
                "AVAILABLE": "available",
                "UNINDEXED": "available",
                "MISSING": "unavailable",
            }.get(dataset, dataset.lower())
            items = (
                [
                    {
                        "id": "registered-one",
                        "dataset_id": dataset,
                        "logical_path": "immutable measurements ü.bin",
                        "size_bytes": "9007199254740993",
                        "availability": "available",
                    }
                ]
                if dataset == "AVAILABLE"
                else []
            )
            h.reply(
                200,
                {
                    **self.page(items),
                    "storage": {
                        "availability": availability,
                        "index_available": dataset != "UNINDEXED",
                        "native_metadata": "{}",
                    },
                },
            )
        else:
            return super().get(h, route)
        return True

    def write(self, h, route, body):
        parts = [unquote(x) for x in route.split("/")]
        snapshot_create = parts[0] == "entities" and len(parts) == 4 and parts[3] == "snapshots"
        if parts[0] not in ["entity-files", "snapshots"] and not snapshot_create:
            return super().write(h, route, body)
        key = h.headers.get("Idempotency-Key")
        revision = h.headers.get("If-Match")
        self.requests.append(
            {
                "key": key,
                "revision": revision,
                "method": h.command,
                "body": copy.deepcopy(body),
                "route": route,
            }
        )
        if key in self.receipts:
            h.reply(202, self.receipts[key])
            return True
        if self.reject_file:
            h.reply(self.reject_file, problem(self.reject_file, "revision_mismatch"))
            return True
        before = copy.deepcopy((self.files, self.snapshots, self.entries, self.version))
        if snapshot_create:
            assert revision == f'"{self.owner_revision}"'
            identifier = f"snapshot-{len(self.snapshots) + 1}"
            owner = {"kind": parts[1], "id": parts[2]}
            entries = [
                {
                    "file_id": f["id"],
                    "file_version": f["version"],
                    "logical_path": f["logical_path"],
                    "size_bytes": f["size_bytes"],
                }
                for f in self.files.values()
                if f["owner"] == owner and f["state"] == "active" and f["kind"] == "file"
            ]
            snapshot = {
                "id": identifier,
                "revision": "snapshot:1",
                "owner": owner,
                "label": body["label"],
                "created": {"actor_id": "researcher", "at": STAMP},
                "file_count": str(len(entries)),
            }
            self.snapshots[identifier], self.entries[identifier] = snapshot, entries
            operation, result = "create_snapshot", {"kind": "snapshot", "value": snapshot}
        elif parts[0] == "snapshots":
            snapshot = self.snapshots[parts[1]]
            assert revision == f'"{snapshot["revision"]}"' and body is None
            del self.snapshots[parts[1]]
            operation, result = (
                "delete_snapshot",
                {
                    "kind": "deletion",
                    "value": {"target_type": "snapshot", "target_id": parts[1], "purged": False},
                },
            )
        elif parts == ["entity-files", "directories"]:
            assert revision is None
            value = file(f"created-{len(self.files)}", body["name"], True, body["parent_id"])
            value["owner"] = body["owner"]
            self.files[value["id"]] = value
            operation, result = "create_directory", {"kind": "entity_file", "value": value}
        else:
            value = copy.deepcopy(self.files[parts[1]])
            assert revision == f'"{value["revision"]}"'
            action = (
                parts[2] if len(parts) == 3 else ("update" if h.command == "PATCH" else "trash")
            )
            if action == "update":
                value.update(body)
                value["annotation_modified"] = {"actor_id": "researcher", "at": STAMP}
            elif action in ("move", "copy"):
                value.update(
                    owner=body["destination_owner"],
                    parent_id=body["destination_parent_id"],
                    name=body.get("name", value["name"]),
                )
                value["logical_path"] = value["name"]
                if action == "copy":
                    value["id"] = f"copy-{len(self.files)}"
            elif action == "restore":
                value.update(
                    state="active",
                    parent_id=body.get("destination_parent_id", value["parent_id"]),
                    name=body.get("name", value["name"]),
                )
            elif len(parts) == 3 and action == "trash":
                assert body is None
                del self.files[value["id"]]
                operation, result = (
                    "purge_entity_file",
                    {
                        "kind": "deletion",
                        "value": {
                            "target_type": "entity_file",
                            "target_id": value["id"],
                            "purged": True,
                        },
                    },
                )
            else:
                assert body is None
                value["state"] = "trashed"
            if not (len(parts) == 3 and action == "trash"):
                value["revision"] = f"file:{self.version + 1}"
                self.files[value["id"]] = value
                operation, result = f"{action}_entity_file", {"kind": "entity_file", "value": value}
        self.version += 1
        after = copy.deepcopy((self.files, self.snapshots, self.entries, self.version))
        receipt = {
            "id": key,
            "revision": "operation:1",
            "operation_id": operation,
            "state": "queued" if self.pending else "completed",
            "accepted_at": STAMP,
            "updated_at": STAMP,
            "cancellable": self.pending,
        }
        if self.pending:
            self.files, self.snapshots, self.entries, self.version = before
            self.pending_file = (receipt, result, after)
        else:
            receipt["result"] = result
        self.receipts[key] = receipt
        if self.drop:
            self.drop = False
            h.close_connection = True
            h.connection.shutdown(2)
        else:
            h.reply(202, receipt)
        return True

    def finish_file(self):
        receipt, result, after = self.pending_file
        self.files, self.snapshots, self.entries, self.version = after
        receipt.update(state="completed", cancellable=False, result=result)
