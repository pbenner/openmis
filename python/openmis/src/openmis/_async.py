"""Asynchronous pooled HTTPX adapter."""

from __future__ import annotations

import asyncio
import time
from concurrent.futures import Executor
from typing import Any, Self

import httpx

from . import models as m
from .errors import (
    Error,
    ProtocolError,
    RequestTimeout,
    ResponseTooLarge,
    TransportError,
    UnsupportedOperation,
)
from .options import ClientOptions
from .streaming import AsyncDownloadStream, ByteRange
from .transport import BOOTSTRAP, BaseTransport, Call, decode_payload


class AsyncTransport(BaseTransport):
    def __init__(
        self,
        endpoint: str,
        *,
        options: ClientOptions | None = None,
        transport: httpx.AsyncBaseTransport | None = None,
        page_executor: Executor | None = None,
    ) -> None:
        super().__init__(endpoint, options)
        self._http = httpx.AsyncClient(
            transport=transport,
            timeout=self.options.timeout,
            trust_env=False,
            follow_redirects=False,
        )
        self._negotiation = asyncio.Lock()
        self._page_executor = page_executor

    async def __aenter__(self) -> Self:
        return self

    async def __aexit__(self, *_: object) -> None:
        await self.aclose()

    async def aclose(self) -> None:
        await self._http.aclose()
        self._token, self._operations = None, None

    async def wait_operation(
        self, operation_id: str, *, timeout: float = 60.0, poll_interval: float = 0.1
    ) -> m.OperationResult:
        from .helpers import wait_operation_async

        return await wait_operation_async(
            self, operation_id, timeout=timeout, poll_interval=poll_interval
        )

    async def negotiate(self) -> m.Capabilities:
        return await self._invoke("get_capabilities", {}, {}, {}, None, None)  # type: ignore[no-any-return]

    async def _invoke(
        self,
        operation: str,
        paths: dict[str, str],
        query: dict[str, Any],
        headers: dict[str, str],
        body: Any,
        byte_range: ByteRange | None,
        *,
        _deadline: float | None = None,
    ) -> Any:
        call = self._prepare(operation, paths, query, headers, body, byte_range)
        if operation not in BOOTSTRAP:
            async with self._negotiation:
                if self._operations is None:
                    await self._invoke(
                        "get_capabilities", {}, {}, {}, None, None, _deadline=_deadline
                    )
                if self._operations is None or operation not in self._operations:
                    raise UnsupportedOperation(operation)
        if operation == "get_capabilities":
            self._operations = None
        try:
            value = await self._send(call, _deadline)
        finally:
            if operation == "delete_session":
                self._token, self._operations = None, None
                self._http.cookies.clear()
        if operation in ("create_session", "complete_session", "refresh_session") and isinstance(
            value, m.Session
        ):
            await self.negotiate()
        return value

    async def _send(self, call: Call, outer_deadline: float | None = None) -> Any:
        deadline = time.monotonic() + self.options.retry_budget
        if outer_deadline is not None:
            deadline = min(deadline, outer_deadline)
        for attempt in range(self.options.max_retries + 1):
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                raise RequestTimeout(call.operation)
            response = None
            retained = False
            try:
                async with asyncio.timeout(min(remaining, self.options.timeout)):
                    request = self._http.build_request(
                        call.method,
                        call.url,
                        headers=call.headers,
                        content=call.content,
                        timeout=min(remaining, self.options.timeout),
                    )
                    response = await self._http.send(request, stream=True)
                    if response.status_code in call.statuses and call.binary:
                        result = AsyncDownloadStream(response, call.byte_range, call.operation)
                        retained = True
                        return result
                    declared = response.headers.get("content-length")
                    if declared is not None:
                        try:
                            length = int(declared)
                        except ValueError:
                            raise ProtocolError("Content-Length") from None
                        if length > self.options.max_response_bytes:
                            raise ResponseTooLarge("HTTP response")
                    content = bytearray()
                    async for chunk in response.aiter_bytes(chunk_size=64 * 1024):
                        if len(content) + len(chunk) > self.options.max_response_bytes:
                            raise ResponseTooLarge("HTTP response")
                        content.extend(chunk)
                    if (
                        self._page_executor is not None
                        and response.status_code in call.statuses
                        and call.schema == m.EntityPage._schema_ref
                    ):
                        # Only successful page bodies go to the caller's executor.
                        # Credentials, response headers, errors and session state
                        # stay on the owning event loop, as does the deadline.
                        payload = bytes(content)
                        self._response_schema(call, response, payload)
                        return await asyncio.get_running_loop().run_in_executor(
                            self._page_executor, decode_payload, call.schema, payload
                        )
                    return self._decode(call, response, bytes(content))
            except (TimeoutError, httpx.TimeoutException):
                error: Exception = RequestTimeout(call.operation)
            except httpx.TransportError:
                error = TransportError(call.operation)
            except Error as caught:
                error = caught
            finally:
                if response is not None and not retained:
                    await response.aclose()
            delay = self._retry(call, error, attempt, response)
            if delay is None:
                raise error from None
            if delay >= deadline - time.monotonic():
                raise RequestTimeout(call.operation) from None
            await asyncio.sleep(delay)
        raise RequestTimeout(call.operation)
