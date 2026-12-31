"""Explicit isolated SDK clients; no ambient proxy, endpoint or authentication."""

import asyncio
import multiprocessing
import os
from concurrent.futures import ProcessPoolExecutor
from contextlib import AsyncExitStack
from datetime import UTC, datetime, timedelta
from pathlib import Path

import httpx
from openmis import AsyncClient, ClientOptions


class Clients:
    def __init__(self, bindings):
        self.bindings, self.stack, self.rows = bindings, AsyncExitStack(), []

    async def open(self, plan):
        # A ready 50-item page takes more CPU to validate than the time
        # between arrivals. Share a bounded pool across sessions and replicas.
        workers = min(16, len(os.sched_getaffinity(0)), plan["sessions"])
        pages = self.stack.enter_context(
            ProcessPoolExecutor(
                max_workers=workers, mp_context=multiprocessing.get_context("spawn")
            )
        )
        sockets = []
        for api in self.bindings["apis"]:
            path = api["ready"].get("socket")
            if path is None:
                sockets.append(None)
                continue
            path = Path(path)
            if not path.is_absolute() or not path.is_socket():
                raise ValueError("An existing absolute fixture socket is required")
            parent = os.open(path.parent, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
            self.stack.callback(os.close, parent)
            sockets.append(f"/proc/self/fd/{parent}/{path.name}")
        for session in self.bindings["sessions"]:
            clients = []
            for api, socket in zip(self.bindings["apis"], sockets, strict=True):
                transport = httpx.AsyncHTTPTransport(
                    uds=socket,
                    retries=0,
                    limits=httpx.Limits(max_connections=1, max_keepalive_connections=1),
                )
                client = AsyncClient(
                    api["ready"]["endpoint"].rstrip("/") + "/api/v1/",
                    transport=transport,
                    page_executor=pages,
                    options=ClientOptions(
                        bearer_token=session["token"],
                        allow_loopback_http=True,
                        timeout=10,
                        retry_budget=10,
                        max_retries=0,
                        max_response_bytes=2 * 1024 * 1024,
                    ),
                )
                clients.append(await self.stack.enter_async_context(client))
            self.rows.append(clients)
        limit = asyncio.Semaphore(16)
        generations = set()
        minimum_expiry = datetime.now(UTC) + timedelta(
            seconds=plan["warmup_seconds"] + plan["measurement_seconds"] + 900
        )

        async def verify(index, clients):
            async with limit:
                for client in clients:
                    capabilities = await client.negotiate()
                    if (
                        capabilities.active_family != "openmis"
                        or capabilities.write_mode != "enabled"
                        or capabilities.search_index_state != "ready"
                    ):
                        raise ValueError(
                            "Load requires an enabled native generation and ready search"
                        )
                    generations.add((capabilities.installation_id, capabilities.epoch))
                observed = await clients[index % len(clients)].get_session()
                expected = self.bindings["sessions"][index]
                if (
                    observed.mode != "bearer"
                    or observed.id != expected["id"]
                    or observed.identity.id != expected["identity_id"]
                    or datetime.fromisoformat(observed.expires_at.replace("Z", "+00:00"))
                    < minimum_expiry
                ):
                    raise ValueError("Load session identity or remaining lifetime is insufficient")

        async with asyncio.TaskGroup() as group:
            for index, clients in enumerate(self.rows):
                group.create_task(verify(index, clients))
        if len(generations) != 1:
            raise ValueError("Load replicas do not share one installation and generation")
        self.generation = next(iter(generations))
        return self

    async def __aenter__(self):
        await self.stack.__aenter__()
        return self

    async def __aexit__(self, *args):
        return await self.stack.__aexit__(*args)
