"""Generate explicit sync/async method signatures from the public operation catalog."""

import argparse
import json
from pathlib import Path


def reference(schema):
    return "m." + (
        "ModelBundle"
        if schema["$ref"] == "./model-bundle.schema.json"
        else schema["$ref"].rsplit("/", 1)[-1]
    )


def generate(root):
    api = json.loads((root / "specs/001-openmis-foundation/contracts/openapi.json").read_text())
    for asynchronous in (False, True):
        name = "AsyncClient" if asynchronous else "Client"
        parent = "AsyncTransport" if asynchronous else "SyncTransport"
        module = "_async" if asynchronous else "_sync"
        reader = "AsyncReader" if asynchronous else "BinaryIO"
        stream = "AsyncDownloadStream" if asynchronous else "DownloadStream"
        upload = "read_async_upload" if asynchronous else "read_upload"
        prefix = "async " if asynchronous else ""
        wait = "await " if asynchronous else ""
        lines = [
            '"""Generated operation methods; shared transport owns HTTP policy."""',
            "from __future__ import annotations",
            "from typing import cast",
            "from . import models as m",
            f"from .{module} import {parent}",
            f"from .streaming import ByteRange, {stream}, {upload}, chunk_headers",
            "from .streaming import AsyncReader" if asynchronous else "from typing import BinaryIO",
            f"class {name}({parent}):",
        ]
        for methods in api["paths"].values():
            for operation in methods.values():
                if not isinstance(operation, dict) or "operationId" not in operation:
                    continue
                op = operation["operationId"]
                params = [
                    api["components"]["parameters"][p["$ref"].rsplit("/", 1)[-1]]
                    if "$ref" in p
                    else p
                    for p in operation.get("parameters", [])
                ]
                args, keywords, paths, query, headers = ["self"], [], [], [], []
                for param in params:
                    field = param["name"]
                    if param["in"] == "path":
                        args.append(f"{field}: " + ("m.EntityKind" if field == "kind" else "str"))
                        paths.append(f"{field!r}: {field}")
                    elif param["in"] == "query":
                        annotation = (
                            "m.FilterExpression"
                            if "content" in param
                            else ("int" if param["schema"].get("type") == "integer" else "str")
                        )
                        keywords.append(f"{field}: {annotation} | None = None")
                        query.append(f"{field!r}: {field}")
                    elif field in ("Idempotency-Key", "If-Match"):
                        pyname = {"Idempotency-Key": "idempotency_key", "If-Match": "if_match"}[
                            field
                        ]
                        keywords.append(f"{pyname}: str")
                        headers.append(f"{field!r}: {pyname}")
                    elif field == "Range":
                        keywords.append("byte_range: ByteRange | None = None")
                content = operation.get("requestBody", {}).get("content", {})
                preparation = []
                body = "None"
                if "application/json" in content:
                    args.append("body: " + reference(content["application/json"]["schema"]))
                    body = "body"
                elif "application/octet-stream" in content:
                    args.append(f"body: {reader}")
                    keywords += ["length: int", "sha256: str"]
                    preparation += [f"        content = {wait}{upload}(body, length, sha256)"]
                    body = "content"
                headers_text = (
                    "{" + ", ".join(headers) + "}"
                    if body != "content"
                    else "chunk_headers(length, sha256)"
                )
                success = next(
                    value for code, value in operation["responses"].items() if code.startswith("2")
                )
                response = success.get("content", {})
                result = (
                    reference(response["application/json"]["schema"])
                    if "application/json" in response
                    else stream
                    if "application/octet-stream" in response
                    else "None"
                )
                if keywords:
                    args += ["*", *keywords]
                byte_range = "byte_range" if any(p["name"] == "Range" for p in params) else "None"
                lines += [f"    {prefix}def {op}({', '.join(args)}) -> {result}:", *preparation]
                call = f"{wait}self._invoke({op!r}, {{{', '.join(paths)}}}, {{{', '.join(query)}}}, {headers_text}, {body}, {byte_range})"
                lines += [
                    f"        return cast({result}, {call})"
                    if result != "None"
                    else f"        {call}"
                ]
        (
            root / f"python/openmis/src/openmis/{'async_client' if asynchronous else 'client'}.py"
        ).write_text("\n".join(lines) + "\n")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parents[1])
    generate(parser.parse_args().root)
