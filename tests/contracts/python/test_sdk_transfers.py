"""Transfer helpers preserve server chunk maps, resume receipts and publication identity."""

import asyncio
import hashlib
import importlib
import io
import json

import httpx
import pytest
from openmis import AsyncClient, Client, ClientOptions
from test_sdk import accepted, peer


@pytest.mark.parametrize("asynchronous", [False, True])
@pytest.mark.parametrize("corrupt", [False, True])
def test_resume_multiple_files_and_empty_file_checksums(asynchronous, corrupt):
    transfers = importlib.import_module("openmis.transfers")
    errors = importlib.import_module("openmis.errors")
    payload = b"abc"
    digest = hashlib.sha256(payload).hexdigest()
    snapshot = {
        "id": "transfer",
        "revision": "manifest-rev",
        "target": {
            "kind": "afs",
            "owner": {"kind": "objects", "id": "record"},
            "directory_id": "directory",
        },
        "state": "uploading",
        "chunk_bytes": 8388608,
        "files": [
            {
                "file_key": "a",
                "logical_path": "測定/data",
                "size_bytes": "3",
                "first_chunk_index": "0",
                "chunk_count": "1",
            },
            {
                "file_key": "empty",
                "logical_path": "empty",
                "size_bytes": "0",
                "first_chunk_index": "1",
                "chunk_count": "0",
            },
        ],
        "received_chunks": "1",
        "expires_at": "2026-12-30T00:00:00Z",
        "published_resources": [],
    }
    # Use a valid contract target from the shared corpus to keep the peer independent of implementation.
    corpus = json.loads(
        (__import__("pathlib").Path(__file__).parents[1] / "wire-cases.json").read_text()
    )
    snapshot["target"] = next(
        case["value"] for case in corpus if case["name"] == "api_TransferTarget"
    )
    committed = dict(
        snapshot,
        state="committed",
        published_resources=[{"kind": "entity_file", "id": "published"}],
    )
    receipt = dict(accepted(), state="completed", result={"kind": "transfer", "value": committed})
    transport, seen = peer(
        [
            (200, snapshot),
            (
                200,
                {
                    "items": [
                        {
                            "index": "0",
                            "file_key": "a",
                            "file_offset_bytes": "0",
                            "size_bytes": "3",
                            "sha256": ("0" * 64 if corrupt else digest),
                            "received_at": "2026-12-30T00:00:00Z",
                        }
                    ],
                    "page": {"has_more": False, "next_cursor": None},
                },
            ),
            (202, accepted()),
            (200, receipt),
        ]
    )

    class Reader:
        def __init__(self, value):
            self.reader = io.BytesIO(value)

        async def read(self, size=-1):
            return self.reader.read(size)

    if asynchronous:

        async def run():
            async with AsyncClient(
                "https://fixture.invalid/api/v1/",
                options=ClientOptions(max_retries=0),
                transport=transport,
            ) as client:
                files = [
                    transfers.AsyncUploadFile("a", "測定/data", 3, Reader(payload)),
                    transfers.AsyncUploadFile("empty", "empty", 0, Reader(b"")),
                ]
                return await transfers.resume_upload_async(
                    client, "transfer", files, idempotency_key="finalize-key-0001"
                )

        def execute():
            return asyncio.run(run())
    else:

        def execute():
            with Client(
                "https://fixture.invalid/api/v1/",
                options=ClientOptions(max_retries=0),
                transport=transport,
            ) as client:
                files = [
                    transfers.UploadFile("a", "測定/data", 3, io.BytesIO(payload)),
                    transfers.UploadFile("empty", "empty", 0, io.BytesIO(b"")),
                ]
                return transfers.resume_upload(
                    client, "transfer", files, idempotency_key="finalize-key-0001"
                )

    if corrupt:
        with pytest.raises(errors.ChecksumMismatch):
            execute()
        assert len(seen) == 2
    else:
        result = execute()
        assert result.state == "committed" and result.published_resources[0].id == "published"
        assert [request.method for request in seen] == ["GET", "GET", "POST", "GET"]
        finalization = json.loads(seen[2].content)
        assert finalization == {
            "manifest_revision": "manifest-rev",
            "file_checksums": [
                {"file_key": "a", "sha256": digest},
                {"file_key": "empty", "sha256": hashlib.sha256(b"").hexdigest()},
            ],
        }
        assert seen[2].headers["idempotency-key"] == "finalize-key-0001"
        assert seen[2].headers["if-match"] == '"manifest-rev"'


@pytest.mark.parametrize(
    ("content_type", "valid"),
    [
        ("Application/Octet-Stream ; charset=UTF-8", True),
        ("application/octet-stream; charset=utf-8", True),
        ("text/plain; charset=utf-8", False),
        ("application/octet-stream-extra", False),
        ("application/octet-stream; charset=utf-8, text/html", False),
    ],
)
def test_download_media_type_through_proxy(content_type, valid):
    from openmis.errors import ProtocolError

    transport, _ = peer([])

    def handler(request):
        if request.url.path.endswith("capabilities"):
            reply = transport.handler(request)
            reply.headers["content-type"] = "Application/JSON ; charset=utf-8"
            return reply
        return httpx.Response(200, headers={"content-type": content_type}, content=b"abc")

    with Client(
        "https://fixture.invalid/api/v1/", transport=httpx.MockTransport(handler)
    ) as client:
        if valid:
            with client.download_dataset_file("dataset", "file") as stream:
                assert b"".join(stream.iter_bytes()) == b"abc"
        else:
            with pytest.raises(ProtocolError):
                client.download_dataset_file("dataset", "file")


@pytest.mark.parametrize("asynchronous", [False, True])
def test_download_range_stream_and_truncation(asynchronous):
    errors = importlib.import_module("openmis.errors")
    from openmis import ByteRange

    transport, seen = peer([])
    original = transport.handler

    def handler(request):
        if request.url.path.endswith("capabilities"):
            return original(request)
        seen.append(request)
        assert request.headers["range"] == "bytes=3-5"
        return httpx.Response(
            206,
            headers={
                "content-type": "application/octet-stream",
                "content-length": "3",
                "content-range": "bytes 3-5/9",
            },
            content=b"de",
        )

    transport = httpx.MockTransport(handler)
    if asynchronous:

        async def run():
            async with AsyncClient(
                "https://fixture.invalid/api/v1/", transport=transport
            ) as client:
                async with await client.download_dataset_file(
                    "dataset", "file", byte_range=ByteRange(3, 5)
                ) as stream:
                    async for _ in stream.aiter_bytes(1):
                        pass

        def execute():
            asyncio.run(run())
    else:

        def execute():
            with Client("https://fixture.invalid/api/v1/", transport=transport) as client:
                with client.download_dataset_file(
                    "dataset", "file", byte_range=ByteRange(3, 5)
                ) as stream:
                    list(stream.iter_bytes(1))

    with pytest.raises(errors.ProtocolError):
        execute()
    assert len(seen) == 1


@pytest.mark.parametrize("asynchronous", [False, True])
def test_fresh_upload_sends_bounded_chunks_before_durable_publication(asynchronous):
    from pathlib import Path

    from openmis import transfers
    from openmis._model import decode

    corpus = json.loads((Path(__file__).parents[1] / "wire-cases.json").read_text())
    target = next(case["value"] for case in corpus if case["name"] == "api_TransferTarget")
    transfer = {
        "id": "transfer",
        "revision": "manifest-rev",
        "target": target,
        "state": "created",
        "chunk_bytes": 8388608,
        "files": [
            {
                "file_key": "a",
                "logical_path": "data",
                "size_bytes": "3",
                "first_chunk_index": "0",
                "chunk_count": "1",
            }
        ],
        "received_chunks": "0",
        "expires_at": "2026-12-30T00:00:00Z",
        "published_resources": [],
    }
    created = dict(accepted(), state="completed", result={"kind": "transfer", "value": transfer})
    committed = dict(
        transfer,
        state="committed",
        published_resources=[{"kind": "entity_file", "id": "published"}],
    )
    published = dict(accepted(), state="completed", result={"kind": "transfer", "value": committed})
    transport, seen = peer(
        [
            (202, accepted()),
            (200, created),
            (200, transfer),
            (200, {"items": [], "page": {"has_more": False, "next_cursor": None}}),
            (204, None),
            (202, accepted()),
            (200, published),
        ]
    )
    original = transport.handler

    def handler(request):
        response = original(request)
        return httpx.Response(204) if response.status_code == 204 else response

    transport = httpx.MockTransport(handler)
    typed_target = decode("openapi.json#/components/schemas/TransferTarget", json.dumps(target))
    if asynchronous:

        class Reader:
            def __init__(self):
                self.value = io.BytesIO(b"abc")

            async def read(self, size=-1):
                assert 0 < size <= 8388609
                return self.value.read(size)

        async def run():
            async with AsyncClient(
                "https://fixture.invalid/api/v1/", transport=transport
            ) as client:
                return await transfers.upload_files_async(
                    client,
                    typed_target,
                    [transfers.AsyncUploadFile("a", "data", 3, Reader())],
                    create_key="create-key-00001",
                    finalize_key="finalize-key-0001",
                )

        result = asyncio.run(run())
    else:
        with Client("https://fixture.invalid/api/v1/", transport=transport) as client:
            result = transfers.upload_files(
                client,
                typed_target,
                [transfers.UploadFile("a", "data", 3, io.BytesIO(b"abc"))],
                create_key="create-key-00001",
                finalize_key="finalize-key-0001",
            )
    assert result.published_resources[0].id == "published"
    assert [r.method for r in seen] == ["POST", "GET", "GET", "GET", "PUT", "POST", "GET"]
    assert seen[4].content == b"abc" and seen[4].headers["content-length"] == "3"
    assert seen[4].headers["x-chunk-sha256"] == hashlib.sha256(b"abc").hexdigest()
    assert seen[0].headers["idempotency-key"] == "create-key-00001"


@pytest.mark.parametrize("asynchronous", [False, True])
def test_empty_manifest_is_rejected_before_network(asynchronous):
    from openmis import transfers
    from openmis.errors import ConfigurationError

    transport, seen = peer([])
    if asynchronous:

        async def run():
            async with AsyncClient(
                "https://fixture.invalid/api/v1/", transport=transport
            ) as client:
                await transfers.resume_upload_async(
                    client, "transfer", [], idempotency_key="finalize-key-0001"
                )

        with pytest.raises(ConfigurationError):
            asyncio.run(run())
    else:
        with (
            Client("https://fixture.invalid/api/v1/", transport=transport) as client,
            pytest.raises(ConfigurationError),
        ):
            transfers.resume_upload(client, "transfer", [], idempotency_key="finalize-key-0001")
    assert not seen
