"""Adapt existing native scenarios to persistent, installed typed SDK processes."""

import hashlib
import json
import os
import re
import subprocess
import time
import uuid
from pathlib import Path
from urllib.parse import parse_qs, unquote, urlsplit

from build_sdk_packages import digest
from files_http import FileClient
from sdk_protocol import receive


class BoundaryError(RuntimeError):
    def __init__(self, value):
        self.category = value["category"]
        super().__init__(f"SDK boundary rejected the call: {self.category}")


class SDKClient(FileClient):
    def __init__(self, ready, principal, *, surface, driver, python, relay, root, catalog):
        self.surface, self.driver, self.python = surface, driver, python
        self.relay, self.root, self.catalog = relay, root, catalog
        self.observations, self.calls, self.invocations = [], [], {}
        self.process, self.error_log = None, None
        self.options = {}
        self.environment = {}
        self.routes = []
        for path, methods in catalog["paths"].items():
            for method, operation in methods.items():
                if isinstance(operation, dict) and "operationId" in operation:
                    names = re.findall(r"\{([^}]+)\}", path)
                    pattern = re.sub(r"\{[^}]+\}", "([^/]+)", path)
                    self.routes.append((method.upper(), re.compile(pattern), names, operation))
        self.rebind(ready, principal)

    def rebind(self, ready, principal="fixture_admin", *, token=None):
        self.close()
        self.ready = ready
        self.relay.ready = ready
        self.session = ready["sessions"][principal + ":bearer"] if principal else {"token": token}
        driver = self.driver
        rust = self.surface.startswith("rust-")
        path = Path(driver["rust_binary" if rust else "python_source"])
        checksum = driver["rust_sha256" if rust else "python_sha256"]
        if digest(path) != checksum:
            raise ValueError("Qualified SDK driver changed")
        command = [str(path), self.surface] if rust else [str(self.python), str(path), self.surface]
        env = dict(os.environ)
        env.pop("PYTHONPATH", None)
        env["PYTHONNOUSERSITE"] = "1"
        env.update(self.environment)
        self.error_log = (self.root / ("driver-" + uuid.uuid4().hex + ".stderr.log")).open("x")
        self.process = subprocess.Popen(
            command,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=self.error_log,
            text=True,
            bufsize=1,
            cwd=self.root,
            env=env,
        )
        initialized = self.send(
            {
                "endpoint": self.relay.endpoint + "/api/v1/",
                "token": self.session["token"],
                "allow_loopback_http": True,
                "timeout_seconds": 120,
                "retry_budget_seconds": 120,
                **self.options,
            }
        )
        if initialized != {"kind": "ready"}:
            raise ValueError("SDK process did not initialize")

    def send(self, value):
        self.process.stdin.write(json.dumps(value, separators=(",", ":")) + "\n")
        self.process.stdin.flush()
        return receive(self.process, timeout=125)

    def close(self):
        if self.process is not None:
            self.process.stdin.close()
            try:
                code = self.process.wait(timeout=10)
            except subprocess.TimeoutExpired:
                self.process.kill()
                self.process.wait()
                code = -1
            self.process.stdout.close()
            self.process = None
            self.error_log.close()
            self.error_log = None
            if code:
                raise ValueError("SDK process did not exit cleanly")

    def resolve(self, method, path):
        parsed = urlsplit(path)
        for verb, pattern, names, operation in self.routes:
            match = pattern.fullmatch(parsed.path)
            if method == verb and match is not None:
                params = [
                    self.catalog["components"]["parameters"][p["$ref"].rsplit("/", 1)[-1]]
                    if "$ref" in p
                    else p
                    for p in operation.get("parameters", [])
                ]
                supplied = parse_qs(parsed.query, keep_blank_values=True)
                query = {}
                for name, values in supplied.items():
                    if len(values) != 1:
                        raise ValueError("Repeated query parameters are not a typed SDK call")
                    definition = next(p for p in params if p["in"] == "query" and p["name"] == name)
                    query[name] = (
                        json.loads(values[0])
                        if "content" in definition
                        else int(values[0])
                        if definition["schema"].get("type") == "integer"
                        else values[0]
                    )
                return {
                    "operation": operation["operationId"],
                    "path": dict(zip(names, (unquote(v) for v in match.groups()), strict=True)),
                    "query": query,
                }
        raise ValueError("Request does not map to a public typed operation")

    def raw(self, method, path, body=None, headers=None, *, budget=16_777_216):
        selected = {k.lower(): v for k, v in (headers or {}).items()}
        request = self.resolve(method, path)
        if "idempotency-key" in selected:
            request["idempotency_key"] = selected["idempotency-key"]
        if "if-match" in selected:
            request["if_match"] = selected["if-match"]
        output = self.root / ("download-" + uuid.uuid4().hex)
        request["output_file"] = str(output)
        if body is not None:
            if selected.get("content-type") == "application/octet-stream":
                source = self.root / ("chunk-" + uuid.uuid4().hex)
                source.write_bytes(body)
                request.update(
                    input_file=str(source), length=len(body), sha256=selected["x-chunk-sha256"]
                )
            else:
                request["body_json"] = body.decode()
        if "range" in selected:
            match = re.fullmatch(r"bytes=(\d+)-(\d*)", selected["range"])
            if match is None:
                raise ValueError("The SDK supports one explicit byte range")
            request["range"] = [int(match[1]), int(match[2]) if match[2] else None]
        before = len(self.relay.requests)
        result = self.send(request)
        name = request["operation"]
        if result["kind"] == "error":
            self.calls.append(
                {"operation": name, "outcome": "local_error", "category": result["category"]}
            )
            raise BoundaryError(result)
        until = time.monotonic() + 2
        while True:
            observed = [
                r
                for r in self.relay.requests[before:]
                if r["method"] == method
                and unquote(urlsplit(r["path"]).path) == unquote("/api/v1" + urlsplit(path).path)
            ]
            if observed:
                break
            if time.monotonic() >= until:
                raise ValueError("SDK result lacks an observed public HTTP response")
            time.sleep(0.005)
        actual = observed[-1]
        if result["kind"] == "download":
            if result["length"] > budget:
                raise ValueError("SDK file result exceeds the scenario byte budget")
            raw = output.read_bytes()
            if len(raw) != result["length"] or digest(output) != result["sha256"]:
                raise ValueError("SDK downloaded bytes differ from the driver receipt")
        else:
            raw = b"" if result["kind"] == "empty" else result["json"].encode()
        status = actual["status"]
        if status < 400:
            self.invocations[name] = {
                "method": method,
                "path": path,
                "body": body,
                "headers": headers,
            }
        if (result["kind"] == "problem") != (status >= 400):
            raise ValueError("SDK result and public HTTP status differ")
        typed_problem = None
        if status >= 400:
            problem = json.loads(raw)
            actual_digest = hashlib.sha256(
                json.dumps(problem, sort_keys=True, separators=(",", ":")).encode()
            ).hexdigest()
            if actual_digest != actual["problem_digest"]:
                raise ValueError("Typed SDK problem changed the real service response")
            typed_problem = True
        self.observations.extend(observed)
        self.calls.append(
            {
                "operation": name,
                "outcome": "problem" if status >= 400 else "success",
                "status": status,
                "public_response": actual,
                "typed_problem_preserved": typed_problem,
            }
        )
        response_headers = {k.title(): v for k, v in actual["response_headers"].items()}
        if "etag" in actual["response_headers"]:
            response_headers["ETag"] = actual["response_headers"]["etag"]
        return status, response_headers, raw
