"""Controlled transfer HTTP API for browser tests; no native compatibility claim."""

import copy
import hashlib
from urllib.parse import parse_qs, unquote, urlsplit

from browser_files import Files
from browser_record_forms import STAMP
from test_browser import problem

CHUNK = 8388608


class Transfers(Files):
    def __init__(self):
        super().__init__()
        self.operations += [
            "create_transfer",
            "get_transfer",
            "list_transfer_chunks",
            "put_transfer_chunk",
            "finalize_transfer",
            "cancel_transfer",
            "download_entity_file",
            "download_dataset_file",
        ]
        self.transfers = {}
        self.chunks = {}
        self.transfer_requests = []
        self.puts = []
        self.downloads = []
        self.drop_create = False
        self.drop_chunk = None
        self.put_delay = None
        self.drop_finalize = False
        self.too_late = False
        self.download_fail = None
        self.download_delay = None
        self.download_corrupt = False
        self.download_content_type = "application/octet-stream"
        self.content = b"A" * (CHUNK + 19)
        self.files["one"]["size_bytes"] = str(len(self.content))
        self.dataset_type = copy.deepcopy(self.definition)
        self.dataset_type.update(kind="datasets", code="MEASUREMENT", label="Measurement dataset")

    def get(self, h, route):
        parts = [unquote(x) for x in route.split("/")]
        query = parse_qs(urlsplit(h.path).query)
        if parts[0] == "transfers":
            transfer = self.transfers[parts[1]]
            if len(parts) == 2:
                h.reply(200, transfer, {"ETag": f'"{transfer["revision"]}"'})
            else:
                accepted = []
                for index, content in sorted(self.chunks[parts[1]].items()):
                    file = next(
                        f
                        for f in transfer["files"]
                        if int(f["first_chunk_index"])
                        <= index
                        < int(f["first_chunk_index"]) + int(f["chunk_count"])
                    )
                    accepted.append(
                        {
                            "index": str(index),
                            "file_key": file["file_key"],
                            "file_offset_bytes": str(
                                (index - int(file["first_chunk_index"])) * CHUNK
                            ),
                            "size_bytes": str(len(content)),
                            "sha256": hashlib.sha256(content).hexdigest(),
                            "received_at": STAMP,
                        }
                    )
                h.reply(200, self.paged(accepted, query))
            return True
        if parts == ["types", "datasets"]:
            h.reply(200, self.page([self.dataset_type]))
            return True
        if parts == ["types", "datasets", "MEASUREMENT"]:
            h.reply(200, self.dataset_type)
            return True
        if parts[-1] == "content" and parts[0] in ("entity-files", "datasets"):
            self.downloads.append(
                {
                    "range": h.headers.get("Range"),
                    "if_range": h.headers.get("If-Range"),
                    "version": query.get("version", [None])[0],
                }
            )
            start, end = (
                [int(x) for x in h.headers["Range"].removeprefix("bytes=").split("-")]
                if self.content
                else (0, -1)
            )
            if self.download_fail == start:
                self.download_fail = None
                h.reply(503, problem(503, "storage_unavailable"))
                return True
            if self.download_delay is not None:
                position, started, release = self.download_delay
                if start == position:
                    self.download_delay = None
                    started.set()
                    assert release.wait(10)
            digest = hashlib.sha256(self.content).hexdigest()
            data = self.content[start : end + 1]
            if self.download_corrupt and data:
                data = bytes([data[0] ^ 1]) + data[1:]
            headers = {
                "Content-Type": self.download_content_type,
                "ETag": f'"sha256:{digest}"',
                "X-Content-SHA256": digest,
                "Accept-Ranges": "bytes",
            }
            if self.content:
                headers["Content-Range"] = f"bytes {start}-{end}/{len(self.content)}"
            h.reply(206 if self.content else 200, headers=headers, raw=data)
            return True
        return super().get(h, route)

    def write(self, h, route, body):
        parts = [unquote(x) for x in route.split("/")]
        if parts[0] != "transfers":
            return super().write(h, route, body)
        key = h.headers["Idempotency-Key"]
        revision = h.headers.get("If-Match")
        request = {
            "key": key,
            "revision": revision,
            "body": copy.deepcopy(body),
            "route": route,
            "method": h.command,
        }
        self.transfer_requests.append(request)
        if key in self.receipts:
            previous = next(r for r in self.transfer_requests if r["key"] == key)
            assert request == previous
            h.reply(202, self.receipts[key])
            return True
        receipt = {
            "id": key,
            "revision": "operation:1",
            "state": "completed",
            "accepted_at": STAMP,
            "updated_at": STAMP,
            "cancellable": False,
        }
        if len(parts) == 1:
            assert revision is None
            identifier = f"transfer-{len(self.transfers) + 1}"
            files = []
            first = 0
            for file in body["files"]:
                chunks = (int(file["size_bytes"]) + CHUNK - 1) // CHUNK
                files.append(dict(file, first_chunk_index=str(first), chunk_count=str(chunks)))
                first += chunks
            transfer = {
                "id": identifier,
                "revision": "manifest:1",
                "target": copy.deepcopy(body["target"]),
                "state": "created",
                "chunk_bytes": CHUNK,
                "files": files,
                "received_chunks": "0",
                "expires_at": "2026-12-30T10:00:00Z",
                "published_resources": [],
            }
            self.transfers[identifier] = transfer
            self.chunks[identifier] = {}
            receipt.update(
                operation_id="create_transfer",
                result={"kind": "transfer", "value": copy.deepcopy(transfer)},
            )
            drop = self.drop_create
            self.drop_create = False
        else:
            identifier = parts[1]
            transfer = self.transfers[identifier]
            assert revision == f'"{transfer["revision"]}"'
            if h.command == "DELETE":
                assert body is None
                if self.too_late:
                    h.reply(409, problem(409, "cancellation_too_late"))
                    return True
                transfer.update(state="cancelled")
                receipt.update(
                    operation_id="cancel_transfer",
                    result={"kind": "transfer", "value": copy.deepcopy(transfer)},
                )
                drop = False
            else:
                assert body["manifest_revision"] == transfer["revision"]
                for file, checksum in zip(transfer["files"], body["file_checksums"], strict=True):
                    data = b"".join(
                        self.chunks[identifier][i]
                        for i in range(
                            int(file["first_chunk_index"]),
                            int(file["first_chunk_index"]) + int(file["chunk_count"]),
                        )
                    )
                    assert file["file_key"] == checksum["file_key"]
                    assert hashlib.sha256(data).hexdigest() == checksum["sha256"]
                transfer.update(state="publishing", operation_id=key)
                receipt.update(operation_id="finalize_transfer", state="prepared", cancellable=True)
                drop = self.drop_finalize
                self.drop_finalize = False
        self.receipts[key] = receipt
        if drop:
            h.close_connection = True
            h.connection.shutdown(2)
        else:
            h.reply(202, receipt)
        return True

    def put(self, h, route, body):
        parts = route.split("/")
        assert len(parts) == 4 and parts[0] == "transfers" and parts[2] == "chunks"
        index = int(parts[3])
        assert h.headers["Content-Type"] == "application/octet-stream"
        assert int(h.headers["Content-Length"]) == len(body) <= CHUNK
        assert h.headers["X-Chunk-SHA256"] == hashlib.sha256(body).hexdigest()
        for name in ["If-Match", "Idempotency-Key", "Transfer-Encoding", "Content-Encoding"]:
            assert h.headers.get(name) is None
        self.puts.append((parts[1], index, len(body)))
        previous = self.chunks[parts[1]].setdefault(index, body)
        assert previous == body
        transfer = self.transfers[parts[1]]
        transfer.update(
            received_chunks=str(len(self.chunks[parts[1]])),
            state="uploading",
        )
        if self.put_delay is not None:
            started, release = self.put_delay
            self.put_delay = None
            started.set()
            assert release.wait(10)
        if self.drop_chunk == index:
            self.drop_chunk = None
            h.close_connection = True
            h.connection.shutdown(2)
        else:
            h.reply(204, raw=b"")
        return True

    def finish(self, identifier="transfer-1"):
        transfer = self.transfers[identifier]
        target = transfer["target"]
        if target["kind"] == "dataset_registration":
            resources = [{"kind": "dataset", "id": "published-one"}]
        elif target["kind"] == "entity_file_replacement":
            resources = [{"kind": "entity_file", "id": target["file_id"]}]
        else:
            resources = [
                {"kind": "entity_file", "id": "published-one" if i == 0 else f"published-{i}"}
                for i, _ in enumerate(transfer["files"])
            ]
        for file in transfer["files"]:
            data = b"".join(
                self.chunks[identifier][i]
                for i in range(
                    int(file["first_chunk_index"]),
                    int(file["first_chunk_index"]) + int(file["chunk_count"]),
                )
            )
            file["sha256"] = hashlib.sha256(data).hexdigest()
        transfer.update(state="committed", published_resources=resources)
        self.receipts[transfer["operation_id"]].update(
            state="completed",
            cancellable=False,
            result={"kind": "transfer", "value": copy.deepcopy(transfer)},
        )
