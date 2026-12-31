"""Shared HTTP policy; concrete IO adapters live in _sync and _async."""

from __future__ import annotations

import ipaddress
import math
import re
from dataclasses import dataclass
from typing import Any
from urllib.parse import quote

import httpx

from . import models as m
from ._model import catalog, decode, encode
from .errors import (
    ApiError,
    ConfigurationError,
    ProtocolError,
    RequestTimeout,
    TransportError,
    UnsupportedVersion,
)
from .options import ClientOptions
from .streaming import ByteRange

BOOTSTRAP = frozenset(
    (
        "get_health",
        "get_capabilities",
        "list_auth_providers",
        "create_session",
        "complete_session",
        "get_session",
        "delete_session",
        "refresh_session",
    )
)


@dataclass(frozen=True)
class Call:
    operation: str
    method: str
    url: str
    headers: dict[str, str]
    content: bytes | None
    statuses: tuple[int, ...]
    schema: str | None
    binary: bool
    byte_range: ByteRange | None

    @property
    def replayable(self) -> bool:
        return (
            self.method == "GET"
            or "Idempotency-Key" in self.headers
            or self.operation == "put_transfer_chunk"
        )


def token_header(token: str) -> str:
    if not token or any(ord(c) < 33 or ord(c) > 126 for c in token):
        raise ConfigurationError("Invalid bearer token")
    return "Bearer " + token


def decode_payload(schema: str, content: bytes) -> Any:
    try:
        return decode(schema, content.decode("utf-8"))
    except UnicodeError:
        raise ProtocolError(schema) from None


class BaseTransport:
    def __init__(self, endpoint: str, options: ClientOptions | None) -> None:
        self.options = options or ClientOptions()
        try:
            url = httpx.URL(endpoint)
            loopback = url.host == "localhost"
            if not loopback:
                try:
                    loopback = ipaddress.ip_address(url.host).is_loopback
                except ValueError:
                    pass
            if (
                not url.is_absolute_url
                or not url.host
                or url.userinfo
                or url.query
                or url.fragment
                or not url.path.endswith("/api/v1/")
                or (
                    url.scheme != "https"
                    and not (url.scheme == "http" and self.options.allow_loopback_http and loopback)
                )
            ):
                raise ValueError
        except (ValueError, httpx.InvalidURL):
            raise ConfigurationError("An explicit HTTPS /api/v1/ endpoint is required") from None
        opt = self.options
        if (
            not all(math.isfinite(x) for x in (opt.timeout, opt.retry_budget, opt.retry_delay))
            or not 0 < opt.timeout <= 86400
            or not 0 < opt.retry_budget <= 86400
            or opt.retry_delay < 0
            or not isinstance(opt.max_retries, int)
            or not 0 <= opt.max_retries <= 10
            or not 0 < opt.max_response_bytes <= 512 * 1024 * 1024
        ):
            raise ConfigurationError("Invalid client limits")
        self._endpoint = str(url)
        self._token = token_header(opt.bearer_token) if opt.bearer_token else None
        self._operations: frozenset[str] | None = None

    def _prepare(
        self,
        operation: str,
        paths: dict[str, str],
        query: dict[str, Any],
        headers: dict[str, str],
        body: Any,
        byte_range: ByteRange | None,
    ) -> Call:
        api = catalog()[0]["openapi.json"]
        entries = api["paths"]
        path, method, definition = next(
            (path, method, spec)
            for path, methods in entries.items()
            for method, spec in methods.items()
            if isinstance(spec, dict) and spec.get("operationId") == operation
        )
        for name, value in paths.items():
            if not isinstance(value, str) or not value or value in (".", ".."):
                raise ConfigurationError("Invalid path parameter")
            path = path.replace("{" + name + "}", quote(value, safe=""))
        parameters = [
            api["components"]["parameters"][item["$ref"].rsplit("/", 1)[-1]]
            if "$ref" in item
            else item
            for item in definition.get("parameters", [])
        ]
        query_schemas = {
            item["name"]: item["content"]["application/json"]["schema"]
            for item in parameters
            if item["in"] == "query" and "application/json" in item.get("content", {})
        }
        params = []
        for key, value in query.items():
            if value is not None:
                if key in query_schemas:
                    value = encode(self._reference(query_schemas[key]["$ref"]), value)
                params.append((key, str(value)))
        url = httpx.URL(self._endpoint + path.lstrip("/"))
        if params:
            url = url.copy_merge_params(tuple(params))
        headers = dict(headers)
        if "Idempotency-Key" in headers:
            key = headers["Idempotency-Key"]
            if not 16 <= len(key) <= 128 or any(ord(c) < 32 or ord(c) > 126 for c in key):
                raise ConfigurationError("Invalid idempotency key")
        if "If-Match" in headers and re.fullmatch(r'"[!#-~]*"', headers["If-Match"]) is None:
            raise ConfigurationError("One strong quoted If-Match is required")
        if byte_range is not None:
            headers["Range"] = byte_range.header()
        content = None
        request_content = definition.get("requestBody", {}).get("content", {})
        if "application/json" in request_content:
            content = encode(
                self._reference(request_content["application/json"]["schema"]["$ref"]), body
            ).encode("utf-8")
            headers["Content-Type"] = "application/json"
        elif "application/octet-stream" in request_content:
            content = body
        responses = {
            int(code): value
            for code, value in definition["responses"].items()
            if code.startswith("2")
        }
        response_content = next(iter(responses.values())).get("content", {})
        schema = (
            self._reference(response_content["application/json"]["schema"]["$ref"])
            if "application/json" in response_content
            else None
        )
        if self._token:
            headers["Authorization"] = self._token
        return Call(
            operation,
            method.upper(),
            str(url),
            headers,
            content,
            tuple(responses),
            schema,
            "application/octet-stream" in response_content,
            byte_range,
        )

    @staticmethod
    def _reference(value: str) -> str:
        return "openapi.json" + value if value.startswith("#") else value.removeprefix("./")

    def _response_schema(self, call: Call, response: httpx.Response, content: bytes) -> str | None:
        if response.status_code < 400 and response.status_code not in call.statuses:
            raise ProtocolError("HTTP status")
        schema = (
            "openapi.json#/components/schemas/Problem"
            if response.status_code >= 400
            else call.schema
        )
        if schema is None:
            if content:
                raise ProtocolError("Empty response")
            return None
        if response.headers.get("content-type", "").split(";")[0] not in (
            "application/json",
            "application/problem+json",
        ):
            raise ProtocolError("Content-Type")
        return schema

    def _decode(self, call: Call, response: httpx.Response, content: bytes) -> Any:
        schema = self._response_schema(call, response, content)
        if schema is None:
            return None
        value = decode_payload(schema, content)
        if response.status_code >= 400:
            if not isinstance(value, m.Problem) or value.status != response.status_code:
                raise ProtocolError("Problem status")
            if value.status == 401:
                self._operations = None
            raise ApiError(value)
        if call.operation == "get_capabilities":
            if value.api_version != "1":
                raise UnsupportedVersion("Unsupported API major version")
            self._operations = frozenset(value.operations)
        elif call.operation in (
            "create_session",
            "complete_session",
            "refresh_session",
        ) and isinstance(value, m.Session):
            if (
                value.mode != "bearer"
                or not value.identity.active
                or not isinstance(value.access_token, str)
            ):
                raise ProtocolError("Session")
            self._token = token_header(value.access_token)
            self._operations = None
        return value

    def _retry(
        self, call: Call, error: Exception, attempt: int, response: httpx.Response | None
    ) -> float | None:
        allowed = isinstance(error, (TransportError, RequestTimeout)) or (
            isinstance(error, ApiError)
            and error.problem.status in (429, 502, 503, 504)
            and error.problem.retryable is True
        )
        if not call.replayable or not allowed or attempt >= self.options.max_retries:
            return None
        delay = self.options.retry_delay * 2**attempt
        if response is not None:
            retry_after = response.headers.get("retry-after", "")
            if retry_after.isascii() and retry_after.isdigit():
                delay = max(delay, float(retry_after))
        return float(delay)
