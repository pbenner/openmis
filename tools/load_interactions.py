"""Measured interactions use the public asynchronous SDK and exact-key failover."""

import asyncio
import json
import re
import time
from collections import Counter

from load_engine import Progress
from load_intents import TERMINAL
from openmis import models
from openmis.errors import ApiError, TransportError


def mutation_position(population, sessions, session, ordinal):
    # Rotate each session's disjoint progression to start across the population.
    # Starting all of them at the front concentrates writes in adjacent seed
    # batches, whose specimens deliberately reference one another.
    count = len(range(session, population, sessions))
    start = session * count // sessions
    return session + (start + ordinal) % count * sessions


def seeded_page_result(page):
    # A non-ready index returns HTTP 200 with a status and no matches. Both
    # the fixture type and every generated score range have known matches.
    status = page.page.index_status
    if status in ("rebuilding", "unavailable"):
        return {"succeeded": False, "error": "search_index_" + status}
    if status != "ready" or page.page.index_generation is models.UNSET:
        return {"succeeded": False, "error": "search_index_unverified"}
    if not page.items:
        return {"succeeded": False, "error": "empty_seeded_page"}
    return {"succeeded": True}


class Interactions:
    def __init__(self, inventory, clients, journal, run_id):
        self.inventory, self.clients, self.journal, self.run_id = (
            inventory,
            clients,
            journal,
            run_id,
        )
        self.phase = "measurement"
        self.live = [True] * len(clients[0])
        self.next_api = list(range(len(clients)))
        self.mutations = [0] * len(clients)
        self.counts = Counter()
        self.last_operation = [None] * len(clients)
        self.searches = [
            models.SearchRequest.from_json(json.dumps(q)) for q in inventory["search_queries"]
        ]
        if any(
            query.limit is models.UNSET or not 1 <= query.limit <= 50 for query in self.searches
        ):
            raise ValueError(
                "Every typed load search requires an explicit page limit of at most 50"
            )

    async def call(self, session, progress, method, *args, **kwargs):
        for attempt in range(3):
            live = [i for i, value in enumerate(self.live) if value]
            if not live:
                raise ValueError("No live API replica remains")
            api = live[self.next_api[session] % len(live)]
            self.next_api[session] += 1
            progress.http_requests += 1
            try:
                return await getattr(self.clients[session][api], method)(*args, **kwargs)
            except (TransportError, ApiError) as error:
                category = (
                    f"http_{error.problem.status}"
                    if isinstance(error, ApiError)
                    else type(error).__name__
                )
                progress.http_errors[category] = progress.http_errors.get(category, 0) + 1
                if isinstance(error, ApiError):
                    code = error.problem.code
                    if not re.fullmatch(r"[a-z][a-z0-9_]{0,63}", code):
                        code = "unclassified"
                    if code not in progress.problem_codes and len(progress.problem_codes) >= 64:
                        code = "other"
                    progress.problem_codes[code] = progress.problem_codes.get(code, 0) + 1
                if (
                    attempt == 2
                    or isinstance(error, ApiError)
                    and error.problem.status not in {429, 502, 503, 504}
                ):
                    raise
                progress.retries += 1
                await asyncio.sleep(0.05 * (attempt + 1))

    async def settle(self, intent, progress, *, deadline):
        session, key = intent["session"], intent["key"]
        if intent["operation_id"] is None:
            receipt = await self.call(
                session,
                progress,
                "update_entity",
                "objects",
                intent["target"],
                models.UpdateEntityRequest.from_json(json.dumps(intent["body"])),
                idempotency_key=key,
                if_match=intent["revision"],
            )
            self.journal.acknowledge(key, receipt.id)
            intent = self.journal.get(key)
        operation_id = intent["operation_id"]
        progress.operation_id = operation_id
        self.last_operation[session] = operation_id
        while time.monotonic() < deadline:
            operation = await self.call(session, progress, "get_operation", operation_id)
            if operation.id != operation_id:
                raise ValueError("Mutation receipt changed operation identity")
            if operation.state in TERMINAL:
                if operation.state != "completed":
                    self.journal.finish(key, operation.state, canonical_verified=False)
                    return {"succeeded": False, "error": "operation_" + operation.state}
                result = operation.result
                if (
                    result is models.UNSET
                    or result.kind != "entity"
                    or result.value.id != intent["target"]
                ):
                    raise ValueError("Completed operation result does not identify its target")
                observed = await self.call(
                    session, progress, "get_entity", "objects", intent["target"]
                )
                expected = intent["body"]["properties"]
                for code, value in expected.items():
                    for entity in (observed, result.value):
                        actual = entity.properties.get(code)
                        if actual is None or json.loads(actual.to_json()) != value:
                            raise ValueError(
                                "Mutation canonical readback differs from its exact intent"
                            )
                self.journal.finish(key, "completed", canonical_verified=True)
                return {"succeeded": True}
            await asyncio.sleep(0.1)
        raise TimeoutError("Load operation remains unresolved")

    async def perform(self, session, index, kind, progress):
        self.counts[kind] += 1
        ordinal = self.counts[kind] - 1
        ids = self.inventory["ids"]
        if kind == "browse_detail":
            if ordinal % 2:
                page = await self.call(
                    session,
                    progress,
                    "list_entities",
                    "objects",
                    type_code=self.inventory["type_code"],
                    limit=50,
                )
                return seeded_page_result(page)
            else:
                entity = await self.call(
                    session, progress, "get_entity", "objects", ids[index % len(ids)]
                )
                if entity.id != ids[index % len(ids)]:
                    raise ValueError("Load detail returned a different record")
        elif kind == "typed_search":
            page = await self.call(
                session, progress, "search_entities", self.searches[ordinal % len(self.searches)]
            )
            return seeded_page_result(page)
        elif kind == "operation_file_metadata":
            operation_id = self.last_operation[session]
            if ordinal % 2 and operation_id is not None:
                await self.call(session, progress, "get_operation", operation_id)
            else:
                owners = self.inventory["file_owners"]
                owner = owners[ordinal % len(owners)]
                await self.call(
                    session, progress, "list_entity_files", owner["kind"], owner["id"], limit=50
                )
        elif kind == "mutation":
            position = mutation_position(
                len(ids), len(self.clients), session, self.mutations[session]
            )
            self.mutations[session] += 1
            target = ids[position]
            if self.journal.reserved(target):
                return {"succeeded": False, "error": "target_reserved"}
            current = await self.call(session, progress, "get_entity", "objects", target)
            key = f"{self.run_id}:{self.phase}:{index}"
            intent = dict(
                key=key,
                session=session,
                target=target,
                revision='"' + current.revision + '"',
                phase=self.phase,
                body={
                    "properties": {
                        self.inventory["mutation_property"]: {
                            "kind": self.inventory["mutation_kind"],
                            "value": key,
                        }
                    }
                },
            )
            self.journal.begin(intent)
            return await self.settle(
                self.journal.get(key), progress, deadline=time.monotonic() + 30
            )
        else:
            raise ValueError("Unknown measured interaction kind")
        return {"succeeded": True}

    async def drain(self, *, timeout_seconds=600):
        started = time.monotonic()
        deadline = started + timeout_seconds
        # A bounded group visits pending rows without loading all intents into
        # memory. No mutation is cancelled or resubmitted with a new key.
        failures = Counter()

        async def resolve(intent):
            try:
                async with asyncio.timeout(max(0.001, deadline - time.monotonic())):
                    await self.settle(intent, Progress(), deadline=deadline)
            except Exception as error:
                failures[type(error).__name__] += 1

        # Share the iterator on this event loop so a slow receipt occupies one
        # slot without keeping later keys behind an entire batch.
        pending = iter(self.journal.pending())

        async def worker():
            while time.monotonic() < deadline:
                intent = next(pending, None)
                if intent is None:
                    return
                await resolve(intent)

        await asyncio.gather(*(worker() for _ in range(16)))
        return {
            "seconds": time.monotonic() - started,
            "errors": dict(failures),
            **self.journal.summary(),
        }
