"""Controlled source-review observations; never evidence of real source approval."""

import copy
import hashlib
import json
from urllib.parse import parse_qs, unquote, urlsplit

from browser_processes import Processes
from test_browser import problem


class Proposals(Processes):
    def __init__(self):
        super().__init__()
        self.operations = [
            "list_schema_proposals",
            "get_schema_proposal",
            "create_schema_proposal",
            "update_schema_proposal",
            "export_schema_review_package",
            "check_schema_proposal_review",
        ]
        self.decision = "approved"
        self.verification = "verified"
        self.package = None
        self.package_stale = False
        self.reads = []

    def get(self, h, route):
        parts = [unquote(x) for x in route.split("/")]
        if parts[0] == "operations" and len(parts) == 2 and parts[1] in self.receipts:
            h.reply(200, self.receipts[parts[1]])
        elif parts[0] != "schema-proposals":
            return False
        else:
            self.reads.append(route)
            if self.read_status:
                h.reply(self.read_status, problem(self.read_status, "proposal_unavailable"))
                return True
            query = parse_qs(urlsplit(h.path).query)
            if len(parts) == 1:
                assert query["limit"] == ["1"]
                h.reply(
                    200,
                    {
                        "items": [self.current] if self.current else [],
                        "page": {"next_cursor": None, "has_more": False},
                    },
                )
            elif len(parts) == 3 and parts[2] == "review-package" and self.current:
                self.package = {
                    "proposal": copy.deepcopy(self.current),
                    "diff": [],
                    "source_submission_instructions": [
                        "Controlled fixture: submit through both source repositories; no submission occurs here."
                    ],
                    "contribution_artifact": copy.deepcopy(self.current["candidate_bundle"]),
                }
                if self.package_stale:
                    self.package["proposal"]["revision"] = "later-audit"
                h.reply(200, self.package)
            elif len(parts) == 2 and self.current:
                value = (
                    self.history.get(query["revision"][0])
                    if query.get("revision")
                    else self.current
                )
                h.reply(200, value) if value else h.reply(404, problem(404, "not_found"))
            else:
                h.reply(404, problem(404, "not_found"))
        return True

    def write(self, h, route, body):
        if not route.startswith("schema-proposals"):
            return False
        key, revision = h.headers.get("Idempotency-Key"), h.headers.get("If-Match")
        self.requests.append(
            {"key": key, "revision": revision, "route": route, "body": copy.deepcopy(body)}
        )
        if self.reject:
            h.reply(self.reject, problem(self.reject, "revision_mismatch"))
            return True
        if key in self.receipts:
            h.reply(202, self.receipts[key])
            return True
        if self.current and revision != f'"{self.current["revision"]}"':
            h.reply(412, problem(412, "revision_mismatch"))
            return True
        self.revision += 1
        review = route.endswith("/review-checks")
        if review:
            assert set(body) == {"candidate_revision", "evidence_uris"}
            assert body["candidate_revision"] == self.current["candidate_revision"]
            value = copy.deepcopy(self.current)
            value["review_evidence"] = [
                {
                    "authority_id": authority,
                    "source_repository": f"https://example.invalid/{authority}",
                    "reviewer_id": "controlled-source-maintainer",
                    "decision": self.decision,
                    "candidate_revision": value["candidate_revision"],
                    "candidate_digest": value["candidate_digest"],
                    "base_schema_release_ids": value["base_schema_release_ids"],
                    "evidence_uri": body["evidence_uris"][0],
                    "verification_state": self.verification,
                    "verified_at": "2026-12-29T10:00:00Z"
                    if self.verification == "verified"
                    else None,
                    "policy_revision": "fixture-policy:1",
                }
                for authority in value["authority_ids"]
            ]
            value["state"] = self.decision if self.verification == "verified" else "in_review"
        else:
            digest = hashlib.sha256(
                json.dumps(
                    {"bundle": body["candidate_bundle"], "bases": body["base_schema_release_ids"]},
                    sort_keys=True,
                ).encode()
            ).hexdigest()
            same = self.current and digest == self.current["candidate_digest"]
            value = {
                **copy.deepcopy(body),
                "id": "proposal-one",
                "candidate_revision": self.current["candidate_revision"]
                if same
                else f"candidate:{self.revision}",
                "candidate_digest": digest,
                "proposer_id": "actor",
                "authority_ids": ["source-maintainers-fixture", "dependency-maintainers-fixture"],
                "state": self.current["state"] if same else "draft",
                "review_evidence": copy.deepcopy(self.current["review_evidence"]) if same else [],
            }
        value["revision"] = f"audit:{self.revision}"
        operation = {
            "id": key,
            "revision": "receipt:1",
            "operation_id": "check_schema_proposal_review"
            if review
            else ("update_schema_proposal" if self.current else "create_schema_proposal"),
            "state": "queued" if self.pending else "completed",
            "accepted_at": "2026-12-29T10:00:00Z",
            "updated_at": "2026-12-29T10:00:00Z",
            "cancellable": self.pending,
        }
        self.last = key, value
        self.receipts[key] = operation
        if not self.pending:
            self.complete()
        if self.drop:
            h.close_connection = True
        else:
            h.reply(202, operation)
        return True

    def complete(self):
        key, value = self.last
        self.current = copy.deepcopy(value)
        self.history[value["revision"]] = copy.deepcopy(value)
        self.receipts[key].update(
            state="completed", cancellable=False, result={"kind": "schema_proposal", "value": value}
        )
