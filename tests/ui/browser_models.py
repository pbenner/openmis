"""Controlled model activation API; no native-write or source-approval claims."""

import copy
from datetime import UTC, datetime, timedelta
from urllib.parse import parse_qs, unquote, urlsplit

from test_browser import problem


class Models:
    def __init__(self, bundle):
        self.bundle = copy.deepcopy(bundle)
        self.operations = [
            "list_models",
            "get_model",
            "export_model_bundle",
            "list_model_applications",
            "preview_model",
            "get_model_preview",
            "apply_model_preview",
        ]
        self.native_revision = "native:fixture:1"
        self.active_family = "openmis"
        self.write_mode = "enabled"
        self.model = None
        self.history = []
        self.preview = None
        self.receipts = {}
        self.requests = []
        self.reads = []
        self.pending = False
        self.drop = False
        self.reject = None
        self.read_status = None
        self.last = None
        self.paged = False
        self.blockers = []
        self.changes = [
            {
                "kind": "addition" if i % 2 else "equivalent",
                "definition_path": f"/definitions/object//TYPE_{i:03d}",
                "description": "Controlled native comparison",
                "affected_record_count": "9007199254740993" if i == 54 else "0",
                "blocking": False,
            }
            for i in range(55)
        ]

    def get(self, h, route):
        parts = [unquote(x) for x in route.split("/")]
        if parts[0] == "operations" and len(parts) == 2 and parts[1] in self.receipts:
            h.reply(200, self.receipts[parts[1]])
            return True
        if parts[0] not in {"models", "model-applications", "model-previews"}:
            return False
        query = parse_qs(urlsplit(h.path).query)
        self.reads.append((route, query))
        if self.read_status:
            h.reply(self.read_status, problem(self.read_status, "model_unavailable"))
        elif route in {"models", "model-applications"}:
            assert query["limit"] == ["25"]
            if query.get("model_id"):
                assert query["model_id"] == ["model-one"]
            if query.get("cursor"):
                assert query["cursor"] == ["model-history/+ ü"]
            more = self.paged and not query.get("cursor")
            h.reply(
                200,
                {
                    "items": ([self.model] if self.model else [])
                    if route == "models"
                    else self.history,
                    "page": {
                        "next_cursor": "model-history/+ ü" if more else None,
                        "has_more": bool(more),
                    },
                },
            )
        elif parts == ["models", "model-one"] and self.model:
            h.reply(200, self.model)
        elif parts == ["models", "model-one", "bundle"] and self.model:
            h.reply(200, self.bundle)
        elif parts == ["model-previews", "preview-one"] and self.preview:
            h.reply(200, self.preview)
        else:
            h.reply(404, problem(404, "not_found"))
        return True

    def write(self, h, route, body):
        if not route.startswith("model-previews"):
            return False
        key, revision = h.headers.get("Idempotency-Key"), h.headers.get("If-Match")
        self.requests.append(
            {"key": key, "revision": revision, "route": route, "body": copy.deepcopy(body)}
        )
        if self.reject:
            h.reply(self.reject, problem(self.reject, "activation_rejected"))
            return True
        if key in self.receipts:
            h.reply(202, self.receipts[key])
            return True
        apply = route.endswith("/apply")
        if apply:
            assert revision == f'"{self.preview["revision"]}"'
            assert body == {
                "expected_model_revision": self.preview["current_model_revision"],
                "bundle_revision": self.preview["bundle_revision"],
            }
            value = {
                "id": key,
                "model_id": "model-one",
                "preview_id": self.preview["id"],
                "operation_id": key,
                "source_revision": self.preview["bundle_revision"],
                "model_revision": "native:fixture:2",
                "actor_id": "actor",
                "applied_at": "2026-12-29T10:00:00Z",
                "source": copy.deepcopy(self.preview["source"]),
                "review_evidence": [],
            }
        else:
            assert body["expected_model_revision"] == self.native_revision
            assert set(body) == {"source", "expected_model_revision"}
            value = {
                "id": "preview-one",
                "revision": "preview:1",
                "bundle_revision": "bundle:fixture:1",
                "current_model_revision": self.native_revision,
                "expires_at": (datetime.now(UTC) + timedelta(hours=1)).isoformat(),
                "changes": copy.deepcopy(self.changes),
                "blockers": copy.deepcopy(self.blockers),
                "can_apply": not self.blockers and not any(c["blocking"] for c in self.changes),
                "source": copy.deepcopy(body["source"]),
            }
        operation = {
            "id": key,
            "revision": "receipt:1",
            "operation_id": "apply_model_preview" if apply else "preview_model",
            "state": "queued" if self.pending else "completed",
            "accepted_at": "2026-12-29T10:00:00Z",
            "updated_at": "2026-12-29T10:00:00Z",
            "cancellable": self.pending,
        }
        self.last = key, value, apply
        self.receipts[key] = operation
        if not self.pending:
            self.complete()
        if self.drop:
            h.close_connection = True
        else:
            h.reply(202, operation)
        return True

    def complete(self):
        key, value, apply = self.last
        if apply:
            self.history.append(copy.deepcopy(value))
            self.native_revision = value["model_revision"]
            self.model = {
                "id": "model-one",
                "package_id": self.bundle["package"]["id"],
                "version": self.bundle["package"]["version"],
                "source_revision": value["source_revision"],
                "model_revision": value["model_revision"],
                "installed_at": value["applied_at"],
                "installed_by": value["actor_id"],
                "required_capabilities": self.bundle["requiredCapabilities"],
            }
        else:
            self.preview = copy.deepcopy(value)
        self.receipts[key].update(
            state="completed",
            cancellable=False,
            result={"kind": "model_application" if apply else "model_preview", "value": value},
        )
