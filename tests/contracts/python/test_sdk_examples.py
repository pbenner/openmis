"""Execute all four example surfaces against a local HTTP peer, never a native oracle."""

import copy
import hashlib
import json
import os
import subprocess
import sys
import threading
from collections import deque
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import urlsplit

import pytest

ROOT = Path(__file__).resolve().parents[3]
CORPUS = json.loads((ROOT / "tests/contracts/wire-cases.json").read_text())
API = json.loads((ROOT / "specs/001-openmis-foundation/contracts/openapi.json").read_text())
TOKEN = "example-peer-token"


def wire(name):
    return copy.deepcopy(next(c["value"] for c in CORPUS if c["name"] == "api_" + name))


def receipt(kind="group", value=None):
    result = wire("Operation")
    result.update(state="completed", result={"kind": kind, "value": value or wire("Group")})
    return result


def response(method, path, status, value, body=None, conditional=False):
    return method, "/api/v1" + path, status, value, body, conditional


@pytest.fixture(scope="session")
def rust_workflows():
    process = subprocess.run(
        [
            "cargo",
            "build",
            "--locked",
            "-p",
            "openmis-client",
            "--all-features",
            "--example",
            "workflows",
        ],
        cwd=ROOT,
        capture_output=True,
        text=True,
        timeout=300,
    )
    assert process.returncode == 0, process.stderr
    target = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target"))
    return target / "debug/examples/workflows"


@pytest.fixture
def peer():
    queue, seen, errors = deque(), [], []
    capabilities = wire("Capabilities")
    capabilities.update(
        api_version="1",
        operations=[
            o["operationId"]
            for p in API["paths"].values()
            for o in p.values()
            if isinstance(o, dict) and "operationId" in o
        ],
    )

    class Handler(BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"

        def log_message(self, *_):
            pass

        def do_GET(self):
            content = self.rfile.read(int(self.headers.get("Content-Length", 0)))
            path = urlsplit(self.path).path
            if path == "/api/v1/capabilities":
                status, value = 200, capabilities
            elif queue:
                method, expected_path, status, value, body, conditional = queue.popleft()
                seen.append((self.command, path, self.headers, content))
                if (self.command, path) != (method, expected_path):
                    errors.append((self.command, path, method, expected_path))
                if self.headers.get("Authorization") != "Bearer " + TOKEN:
                    errors.append("Missing configured authentication")
                if body is not None:
                    actual = content if isinstance(body, bytes) else json.loads(content)
                    if actual != body:
                        errors.append((actual, body))
                if self.command == "POST" and self.headers.get("Idempotency-Key") not in (
                    "example-mutation-0001",
                    "example-finalize-0001",
                ):
                    errors.append("Missing retained mutation key")
                if conditional and self.headers.get("If-Match") != '"fixture"':
                    errors.append("Lost caller revision")
            else:
                errors.append((self.command, path, "unscripted request"))
                status, value = 500, wire("Problem")
                value.update(status=500, retryable=False)
            payload = value if isinstance(value, bytes) else json.dumps(value).encode()
            self.send_response(status)
            self.send_header(
                "Content-Type",
                "application/octet-stream"
                if isinstance(value, bytes)
                else "application/problem+json"
                if status >= 400
                else "application/json",
            )
            self.send_header("Content-Length", str(len(payload)))
            self.end_headers()
            self.wfile.write(payload)

        do_POST = do_GET
        do_PUT = do_GET

    server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    yield f"http://127.0.0.1:{server.server_port}/api/v1/", queue, seen, errors
    server.shutdown()
    server.server_close()
    thread.join()


MUTATIONS = {
    "preview-model": (
        "PreviewModelRequest",
        "/model-previews",
        "model_preview",
        "ModelPreview",
        False,
    ),
    "apply-model": (
        "ApplyModelPreviewRequest",
        "/model-previews/fixture/apply",
        "model_application",
        "ModelApplication",
        True,
    ),
    "process-create": ("ProcessDraftRequest", "/processes", "process", "ProcessDefinition", False),
    "process-publish": (
        "PublishProcessRequest",
        "/processes/fixture/publish",
        "process",
        "ProcessDefinition",
        True,
    ),
    "review-create": (
        "SchemaProposalDraftRequest",
        "/schema-proposals",
        "schema_proposal",
        "SchemaProposal",
        False,
    ),
    "review-check": (
        "CheckSchemaReviewRequest",
        "/schema-proposals/fixture/review-checks",
        "schema_proposal",
        "SchemaProposal",
        True,
    ),
    "group-create": ("GroupRequest", "/groups", "group", "Group", False),
    "grant-create": ("CreateGrantRequest", "/grants", "grant", "Grant", False),
    "handover-request": ("CreateHandoverRequest", "/handovers", "handover", "Handover", False),
}
COMMANDS = [
    *MUTATIONS,
    "catalog",
    "files",
    "download",
    "upload",
    "review-export",
    "handover-status",
    "wait",
]


def invocation(surface, tmp_path, endpoint, rust_workflows):
    token = tmp_path / "token"
    token.write_text(TOKEN)
    return (
        [
            sys.executable,
            str(ROOT / "examples/python/workflows.py"),
            "--mode",
            surface.removeprefix("python-"),
        ]
        if surface.startswith("python-")
        else [str(rust_workflows), "--mode", surface.removeprefix("rust-")]
    ) + [
        "--endpoint",
        endpoint,
        "--token-file",
        str(token),
        "--allow-loopback-http",
        "--wait-seconds",
        "5",
    ]


def prepare(command, tmp_path, queue):
    args = [command]
    if command in MUTATIONS:
        request, path, kind, output, conditional = MUTATIONS[command]
        body = wire(request)
        file = tmp_path / "request.json"
        file.write_text(json.dumps(body))
        args += (["fixture"] if conditional else []) + [str(file), "--key", "example-mutation-0001"]
        if conditional:
            args += ["--revision", "fixture"]
        result = receipt(kind, wire(output))
        queue.extend(
            [
                response("POST", path, 202, wire("Operation"), body, conditional),
                response("GET", "/operations/fixture", 200, wire("Operation")),
                response("GET", "/operations/fixture", 200, result),
            ]
        )
        return args, result["result"]
    if command in ("catalog", "files"):
        page, entry, path = (
            ("SchemaCatalogPage", "SchemaCatalogEntry", "/schema-catalog")
            if command == "catalog"
            else ("EntityFilePage", "EntityFile", "/entities/objects/fixture/files")
        )
        value = wire(page)
        value["items"] = [wire(entry)]
        queue.append(response("GET", path, 200, value))
        return args + (["objects", "fixture"] if command == "files" else []), value["items"][0]
    if command == "download":
        queue.append(
            response("GET", "/entity-files/fixture/content", 200, b"complete file\x00\xff")
        )
        return args + ["fixture", str(tmp_path / "download.bin")], None
    if command == "upload":
        return prepare_upload(tmp_path, queue)
    path, value = {
        "review-export": ("/schema-proposals/fixture/review-package", wire("SchemaReviewPackage")),
        "handover-status": ("/handovers/fixture", wire("Handover")),
        "wait": ("/operations/fixture", receipt()),
    }[command]
    queue.append(response("GET", path, 200, value))
    return args + ["fixture"], value["result"] if command == "wait" else value


def prepare_upload(tmp_path, queue):
    content = b"source payload\x00\xff"
    checksum = hashlib.sha256(content).hexdigest()
    request = wire("CreateTransferRequest")
    request["files"][0]["size_bytes"] = str(len(content))
    (tmp_path / "upload.json").write_text(json.dumps(request))
    (tmp_path / "source.bin").write_bytes(content)
    transfer = wire("Transfer")
    transfer["files"] = [{**request["files"][0], "first_chunk_index": "0", "chunk_count": "1"}]
    published = copy.deepcopy(transfer)
    published.update(
        state="committed",
        received_chunks="1",
        published_resources=[{"kind": "dataset", "id": "published-dataset"}],
    )
    queue.extend(
        [
            response("POST", "/transfers", 202, wire("Operation"), request),
            response("GET", "/operations/fixture", 200, receipt("transfer", transfer)),
            response("GET", "/transfers/fixture", 200, transfer),
            response("GET", "/transfers/fixture/chunks", 200, wire("TransferChunkPage")),
            response("PUT", "/transfers/fixture/chunks/0", 204, b"", content),
            response(
                "POST",
                "/transfers/fixture/finalize",
                202,
                wire("Operation"),
                {
                    "manifest_revision": "fixture",
                    "file_checksums": [{"file_key": "fixture", "sha256": checksum}],
                },
                True,
            ),
            response("GET", "/operations/fixture", 200, receipt("transfer", published)),
        ]
    )
    return [
        "upload",
        str(tmp_path / "upload.json"),
        str(tmp_path / "source.bin"),
        "--key",
        "example-mutation-0001",
        "--finalize-key",
        "example-finalize-0001",
    ], published


@pytest.mark.parametrize("surface", ["python-sync", "python-async", "rust-blocking", "rust-async"])
@pytest.mark.parametrize("command", COMMANDS)
def test_workflow_command_runs_from_unrelated_directory(
    surface, command, tmp_path, peer, rust_workflows
):
    endpoint, queue, seen, errors = peer
    directory = tmp_path / "independent working directory Größe"
    directory.mkdir()
    arguments, expected = prepare(command, directory, queue)
    process = subprocess.run(
        invocation(surface, directory, endpoint, rust_workflows) + arguments,
        cwd=directory,
        capture_output=True,
        text=True,
        timeout=30,
    )
    assert process.returncode == 0, process.stderr
    assert not errors, errors
    assert not queue, list(queue)
    assert TOKEN not in process.stdout + process.stderr
    if command == "download":
        assert (directory / "download.bin").read_bytes() == b"complete file\x00\xff"
    else:
        assert json.loads(process.stdout) == expected
    if command in MUTATIONS:
        assert "Accepted operation: fixture" in process.stderr
        assert [r[0] for r in seen] == ["POST", "GET", "GET"]


@pytest.mark.parametrize("surface", ["python-sync", "python-async", "rust-blocking", "rust-async"])
def test_example_denial_is_nonzero_without_success_or_secret(
    surface, tmp_path, peer, rust_workflows
):
    endpoint, queue, _, errors = peer
    problem = wire("Problem")
    problem.update(status=403, code="permission_denied", retryable=False)
    queue.append(response("GET", "/schema-catalog", 403, problem))
    process = subprocess.run(
        invocation(surface, tmp_path, endpoint, rust_workflows) + ["catalog"],
        cwd=tmp_path,
        capture_output=True,
        text=True,
        timeout=30,
    )
    assert process.returncode != 0
    assert "permission_denied" in process.stderr
    assert process.stdout == ""
    assert TOKEN not in process.stderr
    assert not errors
    assert not queue
