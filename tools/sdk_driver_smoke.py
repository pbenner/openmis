"""Check every driver mapping against synthetic wire fixtures; never native acceptance."""

import argparse
import copy
import hashlib
import json
import re
import subprocess
import threading
from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import urlsplit

from build_sdk_packages import digest
from sdk_protocol import receive


@contextmanager
def peer(api, corpus):
    operations = {}
    values = {
        case["name"].removeprefix("api_"): case["value"]
        for case in corpus
        if case["name"].startswith("api_")
    }
    for path, methods in api["paths"].items():
        for method, operation in methods.items():
            if isinstance(operation, dict) and "operationId" in operation:
                operations[operation["operationId"]] = (method.upper(), path, operation)
    observed, failures, expected = [], [], {"name": None, "denied": False}
    content = b"Conformance stream\x00\xff"

    class Handler(BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"

        def log_message(self, *_):
            pass

        def do_GET(self):
            body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
            path = urlsplit(self.path).path.removeprefix("/api/v1")
            selected = next(
                (
                    (name, op)
                    for name, (method, template, op) in operations.items()
                    if method == self.command
                    and re.fullmatch(re.sub(r"\{[^}]+\}", "[^/]+", template), path)
                ),
                None,
            )
            if selected is None:
                failures.append((self.command, path))
                self.send_error(404)
                return
            name, op = selected
            if expected["denied"] and expected["name"] == name:
                status, value = 403, copy.deepcopy(values["Problem"])
                value.update(status=403, code="driver_smoke_denied", retryable=False)
                data, kind = json.dumps(value).encode(), "application/problem+json"
            else:
                code, response = next(
                    (k, v) for k, v in op["responses"].items() if k.startswith("2")
                )
                status = int(code)
                payload = response.get("content", {})
                if "application/json" in payload:
                    schema = payload["application/json"]["schema"]["$ref"].rsplit("/", 1)[-1]
                    value = copy.deepcopy(values[schema])
                    if schema in ("Session", "SessionInitiation"):
                        value.update(mode="bearer", access_token="synthetic-issued-session-token")
                        value["identity"]["active"] = True
                    if name == "get_capabilities":
                        value.update(api_version="1", operations=list(operations))
                    data, kind = json.dumps(value).encode(), "application/json"
                elif "application/octet-stream" in payload:
                    data, kind = content, "application/octet-stream"
                else:
                    data, kind = b"", "application/octet-stream"
            observed.append({"operation": name, "status": status, "request_bytes": len(body)})
            self.send_response(status)
            self.send_header("Content-Type", kind)
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        do_POST = do_PATCH = do_DELETE = do_PUT = do_GET

    server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    server.daemon_threads = True
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    try:
        yield (
            f"http://127.0.0.1:{server.server_port}/api/v1/",
            operations,
            values,
            content,
            observed,
            failures,
            expected,
        )
    finally:
        server.shutdown()
        server.server_close()
        thread.join()


def send(process, request):
    process.stdin.write(json.dumps(request) + "\n")
    process.stdin.flush()
    return receive(process)


def request(api, operation, values, source, output):
    params = [
        api["components"]["parameters"][p["$ref"].rsplit("/", 1)[-1]] if "$ref" in p else p
        for p in operation.get("parameters", [])
    ]
    result = {
        "operation": operation["operationId"],
        "path": {
            p["name"]: "objects"
            if p["name"] == "kind"
            else "0"
            if p["name"] == "index"
            else "fixture"
            for p in params
            if p["in"] == "path"
        },
        "idempotency_key": "driver-smoke-intent-001",
        "if_match": '"fixture"',
        "output_file": str(output),
        "input_file": str(source),
        "length": source.stat().st_size,
        "sha256": digest(source),
    }
    body = operation.get("requestBody", {}).get("content", {})
    if "application/json" in body:
        schema = body["application/json"]["schema"]["$ref"].rsplit("/", 1)[-1]
        value = copy.deepcopy(values[schema])
        if schema == "CreateSessionRequest":
            value["session_mode"] = "bearer"
        result["body_json"] = json.dumps(value)
    return result


def run(args):
    driver = json.loads(args.drivers.read_text())
    for file_key, checksum_key in (
        ("rust_binary", "rust_sha256"),
        ("python_source", "python_sha256"),
    ):
        if digest(Path(driver[file_key])) != driver[checksum_key]:
            raise ValueError("Driver build changed")
    api = json.loads(
        (args.root / "specs/001-openmis-foundation/contracts/openapi.json").read_text()
    )
    corpus = json.loads((args.root / "tests/contracts/wire-cases.json").read_text())
    args.output.mkdir(parents=True, exist_ok=False)
    results = {}
    with peer(api, corpus) as (endpoint, operations, values, content, observed, failures, expected):
        source = args.output / "input.bin"
        source.write_bytes(content)
        for surface in ("rust-async", "rust-blocking", "python-sync", "python-async"):
            command = (
                [driver["rust_binary"], surface]
                if surface.startswith("rust")
                else [str(args.python), driver["python_source"], surface]
            )
            results[surface] = {}
            with (args.output / (surface + ".stderr.log")).open("w") as error:
                process = subprocess.Popen(
                    command,
                    stdin=subprocess.PIPE,
                    stdout=subprocess.PIPE,
                    stderr=error,
                    text=True,
                    bufsize=1,
                    cwd=args.output,
                )
                try:
                    assert send(
                        process,
                        {
                            "endpoint": endpoint,
                            "token": "synthetic-driver-token",
                            "allow_loopback_http": True,
                        },
                    ) == {"kind": "ready"}
                    for denied in (False, True):
                        for name, (_, _, operation) in operations.items():
                            expected.update(name=name, denied=denied)
                            before = len(observed)
                            output = args.output / f"{surface}-{name}-{denied}.bin"
                            reply = send(process, request(api, operation, values, source, output))
                            actual = [r for r in observed[before:] if r["operation"] == name]
                            if denied:
                                assert reply["kind"] == "problem", (surface, name, reply)
                                assert json.loads(reply["json"])["code"] == "driver_smoke_denied"
                                assert actual and actual[-1]["status"] == 403, (
                                    surface,
                                    name,
                                    actual,
                                )
                                results[surface][name]["typed_problem"] = True
                            else:
                                assert reply["kind"] in ("json", "download", "empty"), (
                                    surface,
                                    name,
                                    reply,
                                )
                                assert actual and actual[-1]["status"] < 300, (
                                    surface,
                                    name,
                                    actual,
                                )
                                if reply["kind"] == "download":
                                    assert output.read_bytes() == content
                                    assert reply["sha256"] == hashlib.sha256(content).hexdigest()
                                results[surface][name] = {"typed_success": True}
                    process.stdin.close()
                    assert process.wait(timeout=10) == 0
                finally:
                    if process.poll() is None:
                        process.kill()
                        process.wait()
        assert not failures, failures
    result = {
        "format": "openmis.sdk-driver-smoke/1",
        "state": "passed",
        "fixture_kind": "synthetic HTTP peer",
        "native_acceptance": False,
        "drivers": driver,
        "clients": results,
        "requests": observed,
    }
    (args.output / "result.json").write_text(json.dumps(result, indent=2) + "\n")
    print(
        "All 96 typed successes and problem mappings passed on all four driver surfaces; native acceptance remains separate."
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parents[1])
    parser.add_argument("--drivers", type=Path, required=True)
    parser.add_argument("--python", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    for key in ("root", "drivers", "python", "output"):
        setattr(args, key, getattr(args, key).absolute())
    run(args)
