"""Bounded multi-file upload/resume; all mutation keys belong to the caller."""

from __future__ import annotations

import hashlib
import io
from dataclasses import dataclass
from typing import BinaryIO

from . import models as m
from ._model import UNSET
from .async_client import AsyncClient
from .client import Client
from .errors import ChecksumMismatch, ConfigurationError, ProtocolError, TransferUnavailable
from .helpers import iterate_all, iterate_all_async
from .streaming import CHUNK_BYTES, AsyncReader


@dataclass
class UploadFile:
    file_key: str
    logical_path: str
    size: int
    reader: BinaryIO


@dataclass
class AsyncUploadFile:
    file_key: str
    logical_path: str
    size: int
    reader: AsyncReader


@dataclass(frozen=True)
class TransferOptions:
    max_resume_chunks: int = 100000
    timeout: float = 600.0
    poll_interval: float = 0.1

    def validate(self) -> None:
        if (
            not 1 <= self.max_resume_chunks <= 1000000
            or not 0 < self.timeout <= 86400
            or not 0 < self.poll_interval <= 86400
        ):
            raise ConfigurationError("Invalid transfer limits")


def _inputs(files: list[UploadFile] | list[AsyncUploadFile]) -> list[m.TransferFileInput]:
    if not 1 <= len(files) <= 10000:
        raise ConfigurationError("Supply between 1 and 10000 files; empty files are supported")
    keys, paths = set(), set()
    result = []
    for file in files:
        components = file.logical_path.split("/")
        if (
            not file.file_key
            or file.file_key in keys
            or file.logical_path in paths
            or not 0 <= file.size < 2**64
            or any(component in ("", ".", "..") for component in components)
            or "\\" in file.logical_path
            or any(ord(c) < 32 for c in file.logical_path)
        ):
            raise ConfigurationError("Invalid file manifest")
        keys.add(file.file_key)
        paths.add(file.logical_path)
        result.append(
            m.TransferFileInput(
                file_key=file.file_key, logical_path=file.logical_path, size_bytes=str(file.size)
            )
        )
    return result


def _manifest(transfer: m.Transfer, files: list[UploadFile] | list[AsyncUploadFile]) -> None:
    inputs = _inputs(files)
    if transfer.chunk_bytes != CHUNK_BYTES or len(inputs) != len(transfer.files):
        raise ProtocolError("Transfer manifest")
    index = 0
    for expected, actual in zip(inputs, transfer.files, strict=True):
        size = int(expected.size_bytes)
        count = (size + CHUNK_BYTES - 1) // CHUNK_BYTES
        if (
            expected.file_key,
            expected.logical_path,
            expected.size_bytes,
            str(index),
            str(count),
        ) != (
            actual.file_key,
            actual.logical_path,
            actual.size_bytes,
            actual.first_chunk_index,
            actual.chunk_count,
        ):
            raise ProtocolError("Transfer manifest")
        index += count
    if transfer.state not in ("created", "uploading", "staged", "committed"):
        raise TransferUnavailable(transfer.state)


def _transfer(result: m.OperationResult, *, published: bool = False) -> m.Transfer:
    if not isinstance(result, m.OperationResultVariant11):
        raise ProtocolError("Operation transfer result")
    transfer = result.value
    if published and (transfer.state != "committed" or not transfer.published_resources):
        raise ProtocolError("Transfer published resources")
    return transfer


def _receipt(receipts: dict[int, m.TransferChunk], chunk: m.TransferChunk, limit: int) -> None:
    index = int(chunk.index)
    if index in receipts or len(receipts) >= limit:
        raise ProtocolError("Transfer resume chunk budget or duplicate index")
    receipts[index] = chunk


def _received(
    receipts: dict[int, m.TransferChunk], index: int, file_key: str, offset: int, content: bytes
) -> bool:
    chunk = receipts.pop(index, None)
    if chunk is None:
        return False
    if (
        chunk.file_key != file_key
        or int(chunk.file_offset_bytes) != offset
        or int(chunk.size_bytes) != len(content)
    ):
        raise ProtocolError("Transfer chunk mapping")
    if chunk.sha256 != hashlib.sha256(content).hexdigest():
        raise ChecksumMismatch(file_key, index)
    return True


def _read(reader: BinaryIO, size: int) -> bytes:
    content = bytearray()
    while len(content) < size:
        chunk = reader.read(size - len(content))
        if not chunk or len(chunk) > size - len(content):
            raise ConfigurationError("Upload size changed")
        content.extend(chunk)
    return bytes(content)


async def _read_async(reader: AsyncReader, size: int) -> bytes:
    content = bytearray()
    while len(content) < size:
        chunk = await reader.read(size - len(content))
        if not chunk or len(chunk) > size - len(content):
            raise ConfigurationError("Upload size changed")
        content.extend(chunk)
    return bytes(content)


class _BytesReader:
    def __init__(self, value: bytes) -> None:
        self._reader = io.BytesIO(value)

    async def read(self, size: int = -1) -> bytes:
        return self._reader.read(size)


def upload_files(
    client: Client,
    target: m.TransferTarget,
    files: list[UploadFile],
    *,
    create_key: str,
    finalize_key: str,
    options: TransferOptions | None = None,
) -> m.Transfer:
    options = options or TransferOptions()
    options.validate()
    request = m.CreateTransferRequest(target=target, files=_inputs(files))
    operation = client.create_transfer(request, idempotency_key=create_key)
    transfer = _transfer(
        client.wait_operation(
            operation.id, timeout=options.timeout, poll_interval=options.poll_interval
        )
    )
    return resume_upload(client, transfer.id, files, idempotency_key=finalize_key, options=options)


async def upload_files_async(
    client: AsyncClient,
    target: m.TransferTarget,
    files: list[AsyncUploadFile],
    *,
    create_key: str,
    finalize_key: str,
    options: TransferOptions | None = None,
) -> m.Transfer:
    options = options or TransferOptions()
    options.validate()
    request = m.CreateTransferRequest(target=target, files=_inputs(files))
    operation = await client.create_transfer(request, idempotency_key=create_key)
    transfer = _transfer(
        await client.wait_operation(
            operation.id, timeout=options.timeout, poll_interval=options.poll_interval
        )
    )
    return await resume_upload_async(
        client, transfer.id, files, idempotency_key=finalize_key, options=options
    )


def resume_upload(
    client: Client,
    transfer_id: str,
    files: list[UploadFile],
    *,
    idempotency_key: str,
    options: TransferOptions | None = None,
) -> m.Transfer:
    options = options or TransferOptions()
    options.validate()
    _inputs(files)
    transfer = client.get_transfer(transfer_id)
    _manifest(transfer, files)
    if transfer.state == "committed":
        if not transfer.published_resources:
            raise ProtocolError("Transfer published resources")
        return transfer
    receipts: dict[int, m.TransferChunk] = {}

    def fetch(cursor: str | None, limit: int) -> m.TransferChunkPage:
        return client.list_transfer_chunks(transfer_id, cursor=cursor, limit=limit)

    for chunk in iterate_all(fetch, max_pages=min(100000, options.max_resume_chunks + 1)):
        _receipt(receipts, chunk, options.max_resume_chunks)
    checksums = []
    for source, file in zip(files, transfer.files, strict=True):
        digest = hashlib.sha256()
        size = int(file.size_bytes)
        for local in range(int(file.chunk_count)):
            offset = local * CHUNK_BYTES
            index = int(file.first_chunk_index) + local
            content = _read(source.reader, min(CHUNK_BYTES, size - offset))
            digest.update(content)
            if not _received(receipts, index, file.file_key, offset, content):
                client.put_transfer_chunk(
                    transfer_id,
                    str(index),
                    io.BytesIO(content),
                    length=len(content),
                    sha256=hashlib.sha256(content).hexdigest(),
                )
        if source.reader.read(1):
            raise ConfigurationError("Upload size changed")
        checksum = digest.hexdigest()
        if file.sha256 is not UNSET and file.sha256 != checksum:
            raise ChecksumMismatch(file.file_key, None)
        checksums.append(
            m.FinalizeTransferRequestFileChecksumsItem(file_key=file.file_key, sha256=checksum)
        )
    if receipts:
        raise ProtocolError("Transfer unexpected received chunks")
    operation = client.finalize_transfer(
        transfer_id,
        m.FinalizeTransferRequest(manifest_revision=transfer.revision, file_checksums=checksums),
        idempotency_key=idempotency_key,
        if_match='"' + transfer.revision + '"',
    )
    return _transfer(
        client.wait_operation(
            operation.id, timeout=options.timeout, poll_interval=options.poll_interval
        ),
        published=True,
    )


async def resume_upload_async(
    client: AsyncClient,
    transfer_id: str,
    files: list[AsyncUploadFile],
    *,
    idempotency_key: str,
    options: TransferOptions | None = None,
) -> m.Transfer:
    options = options or TransferOptions()
    options.validate()
    _inputs(files)
    transfer = await client.get_transfer(transfer_id)
    _manifest(transfer, files)
    if transfer.state == "committed":
        if not transfer.published_resources:
            raise ProtocolError("Transfer published resources")
        return transfer
    receipts: dict[int, m.TransferChunk] = {}

    async def fetch(cursor: str | None, limit: int) -> m.TransferChunkPage:
        return await client.list_transfer_chunks(transfer_id, cursor=cursor, limit=limit)

    async for chunk in iterate_all_async(
        fetch, max_pages=min(100000, options.max_resume_chunks + 1)
    ):
        _receipt(receipts, chunk, options.max_resume_chunks)
    checksums = []
    for source, file in zip(files, transfer.files, strict=True):
        digest = hashlib.sha256()
        size = int(file.size_bytes)
        for local in range(int(file.chunk_count)):
            offset = local * CHUNK_BYTES
            index = int(file.first_chunk_index) + local
            content = await _read_async(source.reader, min(CHUNK_BYTES, size - offset))
            digest.update(content)
            if not _received(receipts, index, file.file_key, offset, content):
                await client.put_transfer_chunk(
                    transfer_id,
                    str(index),
                    _BytesReader(content),
                    length=len(content),
                    sha256=hashlib.sha256(content).hexdigest(),
                )
        if await source.reader.read(1):
            raise ConfigurationError("Upload size changed")
        checksum = digest.hexdigest()
        if file.sha256 is not UNSET and file.sha256 != checksum:
            raise ChecksumMismatch(file.file_key, None)
        checksums.append(
            m.FinalizeTransferRequestFileChecksumsItem(file_key=file.file_key, sha256=checksum)
        )
    if receipts:
        raise ProtocolError("Transfer unexpected received chunks")
    operation = await client.finalize_transfer(
        transfer_id,
        m.FinalizeTransferRequest(manifest_revision=transfer.revision, file_checksums=checksums),
        idempotency_key=idempotency_key,
        if_match='"' + transfer.revision + '"',
    )
    return _transfer(
        await client.wait_operation(
            operation.id, timeout=options.timeout, poll_interval=options.poll_interval
        ),
        published=True,
    )
