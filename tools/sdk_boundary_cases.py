"""Installed-package evidence and actual native SDK polling/replay boundaries."""

import json
import re
import uuid
from pathlib import Path
from urllib.parse import unquote

from collaboration_fixture import CollaborationFixture
from collaboration_recovery import history, literal, multiset
from compatibility_scenarios import load
from files_crash import sha
from files_lifecycle_observations import path as file_path
from files_lifecycle_observations import rust_tree, upload
from forms_fixture import mutation, prepare
from forms_readback import expected
from governance_http import segment
from native_fixture import digest, write_json
from sdk_client_fixture import BoundaryError, SDKClient
from sdk_record_cases import ready_page
from ui_proxy import relay


def environment_audit(client):
    if client.surface.startswith("rust-"):
        packages = list(
            (Path(client.driver["rust_binary"]).parent / "packages").glob("openmis-client-*/src")
        )
        assert len(packages) == 1
        root = packages[0]
        sources = list(root.rglob("*.rs"))
        pattern = r"(?:std::env::|env::(?:var|vars)|(?:option_)?env!\s*\()"
    else:
        packages = list((client.python.parent.parent / "lib").glob("python*/site-packages/openmis"))
        assert len(packages) == 1
        root = packages[0]
        sources = list(root.rglob("*.py"))
        pattern = r"\b(?:getenv|environ|environb)\b"
    assert sources
    found = [str(p.relative_to(root)) for p in sources if re.search(pattern, p.read_text())]
    assert not found, found
    return {
        "scope": "SDK source audit plus poisoned environment during native calls",
        "sources": {str(p.relative_to(root)): digest(p) for p in sorted(sources)},
        "undocumented_environment_reads": found,
    }


def installed(client):
    path = Path(client.driver["qualification"])
    qualification = load(path)
    assert qualification["state"] == "passed" and qualification["task"] == "T138"
    assert qualification["build"]["artifacts"] == client.driver["packages"]
    observations = (
        qualification["rust"]["checks"]
        if client.surface.startswith("rust-")
        else qualification["python"]
    )
    assert observations and all(
        item["checkout_hidden"] and item["package_read_only"] and item["tests_passed"] > 0
        for item in observations
    )
    assert qualification["unrelated_working_directory"] == "working directory Größe"
    # The same immutable archives were exercised in the recorded mount namespace.
    # Native calls below use those installed packages from a separate Unicode cwd.
    return {
        name: {
            "passed": True,
            "evidence": str(path),
            "sha256": digest(path),
            "scope": "qualified identical package archives in a read-only mount namespace",
        }
        for name in (
            "installed_without_checkout",
            "unrelated_working_directory",
            "spaces_and_unicode",
            "read_only_package",
        )
    }


def isolation(fixture, client):
    with CollaborationFixture.replica(fixture) as ready, relay(ready) as bridge:
        root = client.root / "second endpoint Größe"
        root.mkdir()
        other = SDKClient(
            ready,
            "fixture_observer",
            surface=client.surface,
            driver=client.driver,
            python=client.python,
            relay=bridge,
            root=root,
            catalog=client.catalog,
        )
        try:
            assert bridge.endpoint != client.relay.endpoint
            first = client.get("/auth/session")["identity"]
            second = other.get("/auth/session")["identity"]
            assert (
                first["user_name"] == "fixture_admin" and second["user_name"] == "fixture_observer"
            )
            assert client.get("/auth/session")["identity"] == first
            assert client.ready["pid"] != ready["pid"]
            return {
                "passed": True,
                "pids": [client.ready["pid"], ready["pid"]],
                "endpoints": [client.relay.endpoint, bridge.endpoint],
                "principals": [first["user_name"], second["user_name"]],
                "requests": bridge.requests,
            }
        finally:
            other.close()


def polling_replay(fixture, client, owner):
    path = "/entities/objects/" + segment(owner)
    record = client.get(path)
    before_history = history(fixture, owner)
    key = str(uuid.uuid4())
    body = {"properties": {"FORMS_SCORE": {"kind": "integer", "value": "9007199254741011"}}}
    client.options["max_retries"] = 1
    client.rebind(fixture.ready)
    client.get("/capabilities")
    offset = len(client.relay.requests)
    client.relay.drop_next_write = True
    status, receipt = client.request("PATCH", path, body, record["revision"], key)
    assert status == 202 and receipt["state"] == "queued"
    writes = [r for r in client.relay.requests[offset:] if r["method"] == "PATCH"]
    assert len(writes) == 2 and writes[0]["reply_dropped"] and not writes[1]["reply_dropped"]
    for field in ("request_sha256", "idempotency_key", "precondition"):
        assert writes[0][field] == writes[1][field]
    offset = len(client.relay.requests)
    request = {
        "operation": "wait_operation",
        "path": {"operation_id": receipt["id"]},
        "poll_timeout_ms": 500,
    }
    timed = client.send(request)
    assert timed["kind"] == "error" and timed["category"] == "timeout", timed
    reads = client.relay.requests[offset:]
    assert reads and all(r["method"] == "GET" for r in reads)
    assert client.get("/operations/" + segment(receipt["id"]))["state"] == "queued"
    outcome = fixture.dispatch(receipt["id"])
    assert outcome["dispatch_status"] == "completed"
    assert client.get(path)["properties"]["FORMS_SCORE"]["value"] == "9007199254741011"
    after_history = history(fixture, owner)
    assert not multiset(before_history) - multiset(after_history)
    assert sum((multiset(after_history) - multiset(before_history)).values()) == 1
    assert fixture.rows(
        "SELECT count(*) AS n FROM openmis_control.job WHERE idempotency_key=" + literal(key)
    ) == [{"n": 1}]
    fixture.control(
        "UPDATE openmis_control.operation SET completed_at=clock_timestamp()-interval '8 days' WHERE id="
        + literal(receipt["id"])
    )
    pruned = CollaborationFixture.probe(fixture, "prune_results")
    assert pruned["pruned_results"] >= 1
    assert client.get("/operations/" + segment(receipt["id"]))["result_pruned"]
    offset = len(client.relay.requests)
    error = client.send(request)
    assert error["kind"] == "error" and error["category"] == "result_pruned", error
    reads_pruned = client.relay.requests[offset:]
    assert reads_pruned and all(r["method"] == "GET" for r in reads_pruned)
    client.options.clear()
    client.rebind(fixture.ready)
    return {
        "timeout_does_not_cancel": {
            "passed": True,
            "operation": receipt["id"],
            "poll_requests": reads,
            "eventual_state": "completed",
        },
        "retry_keeps_intent_and_key": {
            "passed": True,
            "writes": writes,
            "native_job_count": 1,
            "native_property_history_additions": 1,
        },
        "pruned_result_does_not_resubmit": {
            "passed": True,
            "operation": receipt["id"],
            "poll_requests": reads_pruned,
            "pruning": pruned,
        },
    }


def values(fixture, client, space):
    record = mutation(
        fixture,
        client,
        "POST",
        "/entities/projects",
        {
            "code": "BOUNDARY_" + client.surface.upper().replace("-", "_"),
            "placement": {"kind": "space", "parent_id": space},
        },
    )["result"]["value"]
    path = "/entities/projects/" + segment(record["id"])
    steps = []
    for body in (
        {"description": None},
        {"description": ""},
        {"placement": {"kind": "space", "parent_id": space}},
    ):
        record = mutation(fixture, client, "PATCH", path, body, record["revision"])["result"][
            "value"
        ]
        steps.append({"request": body, "description": record["description"]})
        native = fixture.reference.rows(
            "openbis_prod",
            "SELECT description FROM projects WHERE perm_id=" + literal(record["id"]),
        )
        assert native == [{"description": record["description"]}]
    assert [s["description"] for s in steps] == [None, "", ""]
    return {"passed": True, "steps": steps, "native_project": record["id"]}


def pagination(client):
    page = ready_page(client, "/entities/objects?limit=1")
    assert page["page"]["has_more"] and len(page["items"]) == 1
    cursor = page["page"]["next_cursor"]
    query = "/entities/objects?limit=1&cursor=" + segment(cursor)
    next_page = ready_page(client, query)
    assert len(next_page["items"]) == 1 and next_page["items"][0]["id"] != page["items"][0]["id"]
    condition = {
        "kind": "predicate",
        "field": "id",
        "operator": "eq",
        "value": {"kind": "text", "value": page["items"][0]["id"]},
    }
    filter_query = "&filters=" + segment(json.dumps(condition))
    filtered = ready_page(client, "/entities/objects?limit=1" + filter_query)
    assert [item["id"] for item in filtered["items"]] == [page["items"][0]["id"]]
    status, problem = client.request("GET", query + filter_query)
    assert status in (400, 409) and problem["code"]
    return {
        "passed": True,
        "first": page["items"][0]["id"],
        "second": next_page["items"][0]["id"],
        "changed_query_status": status,
        "changed_query_without_cursor_succeeds": True,
    }


def unknown_variant(client, owner):
    target = "/api/v1/entities/objects/" + segment(owner)
    observed = []

    def transform(path, status, headers, response):
        if unquote(path) != unquote(target) or status != 200:
            return None
        original = response.read(1_048_577)
        assert len(original) <= 1_048_576
        value = json.loads(original)
        value["kind"] = "future-unsupported-entity-kind"
        delivered = json.dumps(value, separators=(",", ":")).encode()
        changed = {k: v for k, v in headers.items() if k.lower() != "content-length"}
        changed["Content-Length"] = str(len(delivered))
        observed.append(
            {"source_status": status, "fault": "unknown required kind", "injected": True}
        )
        return changed, delivered

    client.relay.response_transform = transform
    try:
        try:
            client.get(target.removeprefix("/api/v1"))
        except BoundaryError as error:
            assert error.category in ("unsupported_variant", "protocol")
            category = error.category
        else:
            assert observed, "Protocol fault did not match the SDK's encoded route"
            raise AssertionError("Unknown required response variant was accepted")
    finally:
        client.relay.response_transform = None
    assert len(observed) == 1
    return {
        "passed": True,
        "category": category,
        "scope": "explicit relay protocol fault applied to a real native response",
        "faults": observed,
    }


def run(fixture, clients):
    result = {}
    context = prepare(fixture, next(iter(clients.values())))
    for surface, client in clients.items():
        print("Native SDK boundaries:", surface, flush=True)
        audit = environment_audit(client)
        client.environment = {
            name: "unused-invalid-environment-configuration"
            for name in (
                "OPENMIS_ENDPOINT",
                "OPENMIS_API_URL",
                "OPENMIS_TOKEN",
                "HTTP_PROXY",
                "HTTPS_PROXY",
                "ALL_PROXY",
            )
        }
        client.environment["NO_PROXY"] = ""
        client.rebind(fixture.ready)
        record = mutation(
            fixture,
            client,
            "POST",
            "/entities/objects",
            {
                "type_code": "FORMS_SPECIMEN",
                "placement": {"kind": "space", "parent_id": context["space"]["id"]},
                "properties": {
                    "FORMS_SCORE": {"kind": "integer", "value": "9007199254740993"},
                    "FORMS_STAGE": {
                        "kind": "vocabulary",
                        "value": {"vocabulary_code": "FORMS_STAGES", "term_code": "RECEIVED"},
                    },
                },
            },
        )["result"]["value"]
        owner = record["id"]
        assert record["properties"]["FORMS_SCORE"]["value"] == "9007199254740993"
        content = bytes(range(251)) * 33
        _, entries = upload(
            fixture, client, owner, {"boundary Größe.bin": content, "empty.txt": b""}
        )
        source = next(item for item in entries if item["name"] == "boundary Größe.bin")
        status, _, partial = client.raw(
            "GET",
            file_path(source["id"]) + "/content?version=" + segment(source["version"]),
            headers={"Range": "bytes=17-103"},
        )
        assert status == 206 and partial == content[17:104]
        file_result = {
            "owner": owner,
            "afs_tree": rust_tree(client, owner),
            "range_sha256": sha(partial),
        }
        result[surface] = {
            **installed(client),
            **polling_replay(fixture, client, owner),
            "two_client_endpoint_isolation": isolation(fixture, client),
            "null_absence_empty": values(fixture, client, context["space"]["id"]),
            "precise_values": {
                "passed": True,
                "value": record["properties"]["FORMS_SCORE"]["value"],
            },
            "query_bound_pagination": pagination(client),
            "unknown_required_variant_rejected": unknown_variant(client, owner),
            "streamed_ranges": {"passed": True, "sha256": file_result["range_sha256"]},
            "records": {},
            "files": file_result,
            "environment_audit": audit,
            "undocumented_environment_reads": audit["undocumented_environment_reads"],
        }

        result[surface]["records"]["record"] = expected(
            client.get("/entities/objects/" + segment(owner))
        )
        write_json(client.root / "native-boundaries.json", result[surface])
    return result
