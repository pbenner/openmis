"""Controlled management replies for browser presentation and retry tests."""

import copy


class Management:
    def __init__(self):
        self.operations = [
            "get_compatibility",
            "create_compatibility_assessment",
            "create_handover",
            "get_handover",
            "update_handover",
        ]
        self.profiles = [{"id": "fixture-profile", "label": "Fixture openBIS 7.0.0"}]
        self.report = {
            "id": "assessment-one",
            "revision": "assessment:1",
            "release": "7.0.0",
            "database_revision": "213 / 001 / 010",
            "state": "incomplete",
            "release_bundle_sha256": "a" * 64,
            "source_commit": None,
            "schema_manifest_id": "fixture-schema",
            "storage_manifest_id": "fixture-storage",
            "issues": [
                {
                    "code": "fixture_storage",
                    "severity": "blocker",
                    "resource": "DSS1",
                    "description": "Storage identity needs verification",
                    "remediation": "Ask the operator to verify the configured storage share.",
                }
            ],
            "certified_capabilities": [],
            "created_at": "2026-12-28T10:00:00Z",
        }
        self.handover = {
            "id": "transfer-one",
            "revision": "handover:3",
            "target_family": "openmis",
            "epoch": "1",
            "state": "blocked",
            "required_checks": ["database_fencing", "ownership_activation"],
            "completed_checks": [],
            "blocking_reasons": ["An outgoing writer still has database access."],
            "updated_at": "2026-12-28T10:00:00Z",
        }
        self.requests = []
        self.receipts = {}
        self.keys = {}
        self.drop = False
        self.reject = None
        self.read_status = None
        self.delay = None

    def get(self, handler, route):
        if route == "compatibility":
            value = copy.deepcopy(self.report)
        elif route == "handovers/transfer-one":
            value = copy.deepcopy(self.handover)
        elif route.startswith("operations/") and route[11:] in self.receipts:
            handler.reply(200, self.receipts[route[11:]])
            return True
        else:
            return False
        if self.delay is not None:
            started, release = self.delay
            started.set()
            release.wait(10)
        if self.read_status:
            handler.reply(self.read_status, self.problem(self.read_status))
        else:
            handler.reply(200, value)
        return True

    @staticmethod
    def problem(status):
        return {
            "type": "about:blank",
            "title": "Request failed",
            "status": status,
            "detail": "The current state changed. Refresh before trying again."
            if status == 412
            else "The requested action is unavailable.",
            "code": "stale_revision" if status == 412 else "fixture_unavailable",
            "trace_id": "browser-fixture",
            "field_errors": [],
        }

    def write(self, handler, route, body):
        names = {
            "compatibility/assessments": "create_compatibility_assessment",
            "handovers": "create_handover",
            "handovers/transfer-one": "update_handover",
        }
        if route not in names:
            return False
        key = handler.headers.get("Idempotency-Key")
        self.requests.append(
            {"route": route, "key": key, "revision": handler.headers.get("If-Match"), "body": body}
        )
        if self.reject:
            handler.reply(self.reject, self.problem(self.reject))
            return True
        if key not in self.keys:
            operation_id = f"management-{len(self.receipts) + 1}"
            self.keys[key] = operation_id
            assessment = names[route] == "create_compatibility_assessment"
            if not assessment:
                self.handover["revision"] = "handover:4"
            self.receipts[operation_id] = {
                "id": operation_id,
                "revision": "2",
                "operation_id": names[route],
                "state": "completed",
                "accepted_at": "2026-12-28T10:00:00Z",
                "updated_at": "2026-12-28T10:00:01Z",
                "cancellable": False,
                "result": {
                    "kind": "compatibility_report" if assessment else "handover",
                    "value": copy.deepcopy(self.report if assessment else self.handover),
                },
            }
        if self.drop:
            handler.close_connection = True
        else:
            operation_id = self.keys[key]
            handler.reply(
                202, self.receipts[operation_id], {"Location": f"operations/{operation_id}"}
            )
        return True
