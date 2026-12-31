"""Client orchestration tests; these deliberately do not claim native load acceptance."""

import asyncio
import importlib
import json
from pathlib import Path
from types import SimpleNamespace

import httpx
import pytest
from openmis import AsyncClient, ClientOptions, models
from openmis.errors import ApiError, TransportError


@pytest.fixture
def workload(monkeypatch, tmp_path):
    monkeypatch.syspath_prepend(str(Path(__file__).parents[1] / "tools"))
    module = importlib.import_module("load_interactions")
    journal = importlib.import_module("load_intents").Journal(tmp_path / "intents.sqlite")
    try:
        yield module, journal
    finally:
        journal.close()


class Peer:
    def __init__(self):
        self.bodies, self.value, self.loss = [], "before", True
        self.operation = SimpleNamespace(id="operation-1", state="completed")

    async def get_entity(self, *_):
        return models.Entity(
            id="record-1",
            kind="objects",
            code="ONE",
            revision="revision-1",
            properties={"LOAD_VALUE": models.ScalarValueVariant1(kind="text", value=self.value)},
            lifecycle="active",
        )

    async def update_entity(self, kind, target, body, **headers):
        self.bodies.append((kind, target, body.to_json(), headers))
        self.value = body.properties["LOAD_VALUE"].value
        self.operation.result = SimpleNamespace(kind="entity", value=await self.get_entity())
        if self.loss:
            self.loss = False
            raise TransportError("update_entity")
        return self.operation

    async def get_operation(self, _):
        return self.operation


def build(module, journal, peer):
    inventory = {
        "ids": ["record-1"],
        "kind": "objects",
        "type_code": "LOAD",
        "mutation_property": "LOAD_VALUE",
        "mutation_kind": "text",
        "search_queries": [],
        "file_owners": [],
    }
    return module.Interactions(inventory, [[peer, peer]], journal, "test-run")


@pytest.mark.parametrize("kind", ["browse_detail", "typed_search"])
@pytest.mark.parametrize(
    ("status", "generation", "populated", "error"),
    [
        ("ready", "generation", True, None),
        ("ready", "generation", False, "empty_seeded_page"),
        ("rebuilding", models.UNSET, False, "search_index_rebuilding"),
        ("unavailable", models.UNSET, False, "search_index_unavailable"),
        (models.UNSET, models.UNSET, True, "search_index_unverified"),
        ("ready", models.UNSET, True, "search_index_unverified"),
    ],
)
def test_seeded_pages_must_return_ready_results(
    workload, kind, status, generation, populated, error
):
    module, journal = workload
    peer = Peer()

    async def page(*_args, **_kwargs):
        return models.EntityPage(
            items=[await peer.get_entity()] if populated else [],
            page=models.PageInfo(
                next_cursor=None,
                has_more=False,
                index_status=status,
                index_generation=generation,
            ),
        )

    peer.list_entities = peer.search_entities = page
    caller = build(module, journal, peer)
    caller.counts["browse_detail"] = 1  # Alternate from detail to listing.
    caller.searches = [models.SearchRequest(kinds=["objects"], limit=50)]
    progress = module.Progress()
    result = asyncio.run(caller.perform(0, 0, kind, progress))
    assert result == ({"succeeded": False, "error": error} if error else {"succeeded": True})
    assert progress.http_requests == 1


def test_response_loss_replays_the_same_intent_and_records_one_acknowledgement(workload):
    module, journal = workload
    peer = Peer()
    caller = build(module, journal, peer)
    progress = module.Progress()
    assert asyncio.run(caller.perform(0, 0, "mutation", progress)) == {"succeeded": True}
    assert len(peer.bodies) == 2 and peer.bodies[0] == peer.bodies[1]
    assert progress.retries == 1 and progress.operation_id == "operation-1"
    assert journal.summary()["completed"] == journal.summary()["acknowledged_total"] == 1


def test_retry_diagnostics_keep_machine_codes_without_problem_details(workload):
    module, journal = workload
    peer = Peer()

    async def busy(*_):
        raise ApiError(
            models.Problem(
                type="urn:openmis:busy",
                title="Busy",
                status=503,
                code="publication_busy",
                detail="private detail",
                trace_id="private trace",
                field_errors=[],
            )
        )

    peer.get_entity = busy
    progress = module.Progress()
    with pytest.raises(ApiError):
        asyncio.run(build(module, journal, peer).call(0, progress, "get_entity", "objects", "one"))
    assert progress.problem_codes == {"publication_busy": 3}
    assert progress.http_errors == {"http_503": 3}
    assert "private" not in json.dumps(vars(progress))


def test_lost_response_and_timeout_leave_a_replayable_reserved_intent(workload):
    module, journal = workload
    peer = Peer()

    async def unavailable(*_args, **_kwargs):
        raise TransportError("update_entity")

    peer.update_entity = unavailable
    caller = build(module, journal, peer)
    with pytest.raises(TransportError):
        asyncio.run(caller.perform(0, 0, "mutation", module.Progress()))
    assert journal.summary()["uncertain"] == 1 and journal.reserved("record-1")
    result = asyncio.run(caller.perform(0, 1, "mutation", module.Progress()))
    assert result == {"succeeded": False, "error": "target_reserved"}
    assert journal.summary()["total"] == 1


def test_success_without_matching_canonical_value_remains_unqualified(workload):
    module, journal = workload
    peer = Peer()
    original = peer.get_entity

    async def wrong_value(*args):
        peer.value = "unexpected"
        return await original(*args)

    peer.get_entity = wrong_value
    caller = build(module, journal, peer)
    with pytest.raises(ValueError, match="readback"):
        asyncio.run(caller.perform(0, 0, "mutation", module.Progress()))
    assert journal.summary()["completed"] == 0
    assert journal.summary()["acknowledged"] == 1


def test_real_sdk_transmits_one_strong_precondition_and_exact_retries(workload):
    module, journal = workload
    requests = []
    record = {
        "id": "record-1",
        "kind": "objects",
        "code": "ONE",
        "revision": "revision-1",
        "properties": {"LOAD_VALUE": {"kind": "text", "value": "before"}},
        "lifecycle": "active",
    }
    operation = {
        "id": "operation-1",
        "revision": "op-1",
        "operation_id": "update_entity",
        "state": "completed",
        "accepted_at": "2026-12-30T00:00:00Z",
        "updated_at": "2026-12-30T00:00:01Z",
        "cancellable": False,
        "result": {"kind": "entity", "value": record},
    }

    def handle(request):
        if request.url.path.endswith("/capabilities"):
            return httpx.Response(
                200,
                json={
                    "api_version": "1",
                    "server_version": "fixture",
                    "installation_id": "fixture",
                    "active_family": "openmis",
                    "write_mode": "enabled",
                    "epoch": "1",
                    "entity_kinds": ["objects"],
                    "property_kinds": ["text"],
                    "operations": ["get_entity", "update_entity", "get_operation"],
                    "features": [],
                    "search_index_state": "ready",
                    "model_revision": "model-1",
                    "max_page_size": 200,
                    "transfer_chunk_bytes": 8388608,
                },
            )
        if request.method == "PATCH":
            requests.append(request)
            record["properties"] = json.loads(request.content)["properties"]
            if len(requests) == 1:
                raise httpx.ReadError("Controlled reply loss", request=request)
            return httpx.Response(202, json=operation)
        return httpx.Response(200, json=operation if "/operations/" in request.url.path else record)

    async def run():
        async with AsyncClient(
            "https://fixture.invalid/api/v1/",
            transport=httpx.MockTransport(handle),
            options=ClientOptions(max_retries=0),
        ) as client:
            caller = build(module, journal, client)
            assert await caller.perform(0, 0, "mutation", module.Progress()) == {"succeeded": True}

    asyncio.run(run())
    assert len(requests) == 2
    assert {request.headers["if-match"] for request in requests} == {'"revision-1"'}
    assert len({request.headers["idempotency-key"] for request in requests}) == 1
    assert requests[0].content == requests[1].content
    assert journal.summary()["completed"] == 1


def test_drain_keeps_visiting_later_keys_while_first_receipt_waits(workload):
    module, journal = workload
    caller = build(module, journal, Peer())
    for i in range(40):
        journal.begin(
            dict(
                key=str(i),
                session=0,
                target=f"record-{i}",
                revision='"r"',
                phase="measurement",
                body={},
            )
        )

    last_seen = asyncio.Event()
    active = peak = 0

    async def resolve(intent, _progress, *, deadline):
        nonlocal active, peak
        active += 1
        peak = max(active, peak)
        key = intent["key"]
        if key == "0":
            await last_seen.wait()
        elif key == "39":
            last_seen.set()
        await asyncio.sleep(0)
        journal.acknowledge(key, "operation-" + key)
        journal.finish(key, "completed", canonical_verified=True)
        active -= 1

    caller.settle = resolve
    result = asyncio.run(caller.drain(timeout_seconds=2))
    assert result["completed"] == 40
    assert result["errors"] == {}
    assert peak == 16


@pytest.mark.parametrize(
    ("population", "sessions"), [(64, 4), (97, 7), (100_000, 50), (1_000_000, 500)]
)
def test_mutations_spread_starts_and_preserve_every_session_target(workload, population, sessions):
    module, _ = workload
    starts = []
    for session in range(sessions):
        assigned = range(session, population, sessions)
        order = [
            module.mutation_position(population, sessions, session, ordinal)
            for ordinal in range(len(assigned))
        ]
        starts.append(order[0])
        assert sorted(order) == list(assigned)
        assert module.mutation_position(population, sessions, session, len(assigned)) == order[0]
    assert starts[0] == 0
    assert starts[-1] >= 3 * population // 4
