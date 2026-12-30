"""Input validation and output shared by the two executable workflow examples."""

from __future__ import annotations

import asyncio
from pathlib import Path
from typing import BinaryIO

from openmis import models as m


def request_text(path: Path) -> str:
    return path.read_text(encoding="utf-8")


def upload_manifest(
    path: Path, source: Path
) -> tuple[m.CreateTransferRequest, m.TransferFileInput]:
    request = m.CreateTransferRequest.from_json(request_text(path))
    if len(request.files) != 1 or int(request.files[0].size_bytes) != source.stat().st_size:
        raise ValueError("Supply exactly one manifest file matching the local source size")
    return request, request.files[0]


class AsyncFileReader:
    """Keep synchronous filesystem reads off the asyncio event loop."""

    def __init__(self, source: BinaryIO) -> None:
        self.source = source

    async def read(self, size: int = -1) -> bytes:
        return await asyncio.to_thread(self.source.read, size)
