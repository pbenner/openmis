"""Persistent installed Python SDK driver. All HTTP calls use public typed methods."""

import argparse
import asyncio
import hashlib
import json
import sys
from contextlib import ExitStack
from importlib.resources import files
from pathlib import Path

from openmis import AsyncClient, ByteRange, Client, ClientOptions, errors
from openmis._model import decode
from openmis.streaming import AsyncDownloadStream, DownloadStream

MAX_FRAME = 76 * 1024 * 1024
API = json.loads(files("openmis.schema").joinpath("openapi.json").read_text())
OPERATIONS = {
    op["operationId"]: op
    for methods in API["paths"].values()
    for op in methods.values()
    if isinstance(op, dict) and "operationId" in op
}


def frame():
    value = sys.stdin.buffer.readline(MAX_FRAME + 1)
    if not value:
        return None
    if len(value) > MAX_FRAME or not value.endswith(b"\n"):
        raise ValueError("Invalid driver frame")
    return json.loads(value)


def emit(value):
    print(json.dumps(value, separators=(",", ":")), flush=True)


def configuration(init):
    return ClientOptions(
        bearer_token=init.get("token"),
        allow_loopback_http=init.get("allow_loopback_http", False),
        timeout=init.get("timeout_seconds", 30),
        retry_budget=init.get("retry_budget_seconds", 30),
        max_retries=init.get("max_retries", 0),
    )


class Reader:
    def __init__(self, source):
        self.source = source

    async def read(self, size=-1):
        return await asyncio.to_thread(self.source.read, size)


def arguments(request, stack, asynchronous):
    if request["operation"] == "wait_operation":
        return [request["path"]["operation_id"]], {
            "timeout": request.get("poll_timeout_ms", 500) / 1000,
            "poll_interval": 0.05,
        }
    operation = OPERATIONS[request["operation"]]
    params = [
        API["components"]["parameters"][p["$ref"].rsplit("/", 1)[-1]] if "$ref" in p else p
        for p in operation.get("parameters", [])
    ]
    args, kwargs = [], {}
    for param in params:
        name = param["name"]
        if param["in"] == "path":
            args.append(request["path"][name])
        if param["in"] == "query" and name in request.get("query", {}):
            value = request["query"][name]
            if "content" in param:
                value = decode(
                    "openapi.json" + param["content"]["application/json"]["schema"]["$ref"],
                    json.dumps(value),
                )
            kwargs[name] = value
        if name in ("If-Match", "Idempotency-Key"):
            key = "if_match" if name == "If-Match" else "idempotency_key"
            kwargs[key] = request[key]
        if name == "Range" and request.get("range") is not None:
            kwargs["byte_range"] = ByteRange(*request["range"])
    content = operation.get("requestBody", {}).get("content", {})
    if "application/json" in content:
        reference = content["application/json"]["schema"]["$ref"]
        args.append(
            decode(
                "openapi.json" + reference
                if reference.startswith("#")
                else reference.removeprefix("./"),
                request["body_json"],
            )
        )
    if "application/octet-stream" in content:
        source = stack.enter_context(Path(request["input_file"]).open("rb"))
        args.append(Reader(source) if asynchronous else source)
        kwargs.update(length=request["length"], sha256=request["sha256"])
    return args, kwargs


def failure(error):
    if isinstance(error, errors.ApiError):
        return {"kind": "problem", "json": error.problem.to_json()}
    categories = [
        (errors.UnsupportedVariant, "unsupported_variant"),
        (errors.ProtocolError, "protocol"),
        (errors.ConfigurationError, "configuration"),
        (errors.UnsupportedVersion, "unsupported_version"),
        (errors.UnsupportedOperation, "unsupported_operation"),
        (errors.RequestTimeout, "timeout"),
        (errors.TransportError, "transport"),
        (errors.ResultPruned, "result_pruned"),
        (errors.OperationCancelled, "cancelled"),
        (errors.ChecksumMismatch, "checksum_mismatch"),
        (errors.TransferUnavailable, "transfer_unavailable"),
    ]
    for cls, category in categories:
        if isinstance(error, cls):
            return {"kind": "error", "category": category, "message": str(error)}
    return {"kind": "error", "category": "driver_input", "message": "Invalid driver input or IO"}


def json_reply(value):
    return {"kind": "empty"} if value is None else {"kind": "json", "json": value.to_json()}


def synchronous(init):
    with Client(init["endpoint"], options=configuration(init)) as client:
        emit({"kind": "ready"})
        while (request := frame()) is not None:
            try:
                with ExitStack() as stack:
                    args, kwargs = arguments(request, stack, False)
                    value = getattr(client, request["operation"])(*args, **kwargs)
                    if isinstance(value, DownloadStream):
                        with value, Path(request["output_file"]).open("xb") as output:
                            digest, length = hashlib.sha256(), 0
                            for chunk in value.iter_bytes():
                                output.write(chunk)
                                digest.update(chunk)
                                length += len(chunk)
                        reply = {"kind": "download", "length": length, "sha256": digest.hexdigest()}
                    else:
                        reply = json_reply(value)
                emit(reply)
            except (errors.Error, OSError, ValueError, KeyError, TypeError) as error:
                emit(failure(error))


async def asynchronous(init):
    async with AsyncClient(init["endpoint"], options=configuration(init)) as client:
        emit({"kind": "ready"})
        while (request := await asyncio.to_thread(frame)) is not None:
            try:
                with ExitStack() as stack:
                    args, kwargs = arguments(request, stack, True)
                    value = await getattr(client, request["operation"])(*args, **kwargs)
                    if isinstance(value, AsyncDownloadStream):
                        with Path(request["output_file"]).open("xb") as output:
                            async with value:
                                digest, length = hashlib.sha256(), 0
                                async for chunk in value.aiter_bytes():
                                    await asyncio.to_thread(output.write, chunk)
                                    digest.update(chunk)
                                    length += len(chunk)
                        reply = {"kind": "download", "length": length, "sha256": digest.hexdigest()}
                    else:
                        reply = json_reply(value)
                emit(reply)
            except (errors.Error, OSError, ValueError, KeyError, TypeError) as error:
                emit(failure(error))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("surface", choices=("python-sync", "python-async"))
    args = parser.parse_args()
    try:
        initial = frame()
        if initial is None:
            raise ValueError("Missing initialization")
        if args.surface == "python-sync":
            synchronous(initial)
        else:
            asyncio.run(asynchronous(initial))
    except (errors.Error, OSError, ValueError, KeyError, TypeError):
        raise SystemExit("SDK driver initialization or framing failed") from None
