"""Owned, bounded binary response streams. Resume explicitly after failures."""

from __future__ import annotations

from collections.abc import AsyncIterator, Iterator
from dataclasses import dataclass
from typing import BinaryIO, Protocol, Self

import httpx

from .errors import ConfigurationError, ProtocolError, RequestTimeout, TransportError

CHUNK_BYTES = 8 * 1024 * 1024


def response_media_type(response: httpx.Response) -> str:
    """Match one media type even when a proxy adds parameters or changes case."""
    values = response.headers.get_list("content-type")
    if len(values) != 1 or "," in values[0]:
        return ""
    return values[0].partition(";")[0].strip(" \t").lower()


class AsyncReader(Protocol):
    async def read(self, size: int = -1) -> bytes: ...


@dataclass(frozen=True)
class ByteRange:
    start: int
    end_inclusive: int | None = None

    def header(self) -> str:
        if (
            self.start < 0
            or self.start >= 2**64
            or (self.end_inclusive is not None and not self.start <= self.end_inclusive < 2**64)
        ):
            raise ConfigurationError("Invalid byte range")
        return f"bytes={self.start}-{self.end_inclusive if self.end_inclusive is not None else ''}"


def chunk_headers(length: int, sha256: str) -> dict[str, str]:
    if (
        not 0 < length <= CHUNK_BYTES
        or len(sha256) != 64
        or any(c not in "0123456789abcdef" for c in sha256)
    ):
        raise ConfigurationError("Invalid chunk length or checksum")
    return {
        "Content-Type": "application/octet-stream",
        "Content-Length": str(length),
        "X-Chunk-SHA256": sha256,
    }


def read_upload(body: BinaryIO, length: int, sha256: str) -> bytes:
    chunk_headers(length, sha256)
    chunks = bytearray()
    while len(chunks) <= length:
        piece = body.read(length + 1 - len(chunks))
        if not piece:
            break
        if len(piece) > length + 1 - len(chunks):
            raise ConfigurationError("Upload reader exceeded requested size")
        chunks.extend(piece)
    if len(chunks) != length:
        raise ConfigurationError("Upload length does not match declaration")
    return bytes(chunks)


async def read_async_upload(body: AsyncReader, length: int, sha256: str) -> bytes:
    chunk_headers(length, sha256)
    chunks = bytearray()
    while len(chunks) <= length:
        piece = await body.read(length + 1 - len(chunks))
        if not piece:
            break
        if len(piece) > length + 1 - len(chunks):
            raise ConfigurationError("Upload reader exceeded requested size")
        chunks.extend(piece)
    if len(chunks) != length:
        raise ConfigurationError("Upload length does not match declaration")
    return bytes(chunks)


class _Download:
    def __init__(
        self, response: httpx.Response, byte_range: ByteRange | None, operation: str
    ) -> None:
        self._response, self._operation = response, operation
        self.content_range = response.headers.get("content-range")
        self.etag = response.headers.get("etag")
        try:
            self.length = int(response.headers["content-length"])
            if (
                self.length < 0
                or response.headers.get("content-encoding", "identity") != "identity"
                or response_media_type(response) != "application/octet-stream"
            ):
                raise ValueError
            if byte_range is None:
                if response.status_code != 200 or self.content_range is not None:
                    raise ValueError
            else:
                if (
                    response.status_code != 206
                    or not self.content_range
                    or not self.content_range.startswith("bytes ")
                ):
                    raise ValueError
                bounds, total_text = self.content_range[6:].split("/")
                first, last = map(int, bounds.split("-"))
                total = int(total_text)
                if (
                    not 0 <= first <= last < total
                    or first != byte_range.start
                    or last - first + 1 != self.length
                    or last
                    != min(
                        byte_range.end_inclusive
                        if byte_range.end_inclusive is not None
                        else total - 1,
                        total - 1,
                    )
                ):
                    raise ValueError
        except (KeyError, ValueError):
            raise ProtocolError("Content-Range") from None
        self._received = 0

    def _count(self, chunk: bytes) -> bytes:
        self._received += len(chunk)
        if self._received > self.length:
            raise ProtocolError("Content-Length")
        return chunk

    def _finish(self) -> None:
        if self._received != self.length:
            raise ProtocolError("Content-Length")


class DownloadStream(_Download):
    def __enter__(self) -> Self:
        return self

    def __exit__(self, *_: object) -> None:
        self.close()

    def close(self) -> None:
        self._response.close()

    def iter_bytes(self, chunk_size: int = 64 * 1024) -> Iterator[bytes]:
        if not 0 < chunk_size <= CHUNK_BYTES:
            raise ConfigurationError("Invalid download chunk size")
        try:
            for chunk in self._response.iter_bytes(chunk_size=chunk_size):
                yield self._count(chunk)
            self._finish()
        except httpx.TimeoutException:
            raise RequestTimeout(self._operation) from None
        except httpx.TransportError:
            raise TransportError(self._operation) from None
        finally:
            self.close()


class AsyncDownloadStream(_Download):
    async def __aenter__(self) -> Self:
        return self

    async def __aexit__(self, *_: object) -> None:
        await self.aclose()

    async def aclose(self) -> None:
        await self._response.aclose()

    async def aiter_bytes(self, chunk_size: int = 64 * 1024) -> AsyncIterator[bytes]:
        if not 0 < chunk_size <= CHUNK_BYTES:
            raise ConfigurationError("Invalid download chunk size")
        try:
            async for chunk in self._response.aiter_bytes(chunk_size=chunk_size):
                yield self._count(chunk)
            self._finish()
        except httpx.TimeoutException:
            raise RequestTimeout(self._operation) from None
        except httpx.TransportError:
            raise TransportError(self._operation) from None
        finally:
            await self.aclose()
