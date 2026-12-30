"""Conveniences must preserve cursors, durable identities and explicit cancellation."""

import asyncio
import importlib

import pytest
from openmis import AsyncClient, Client, ClientOptions
from openmis import models as m
from test_sdk import accepted, peer


@pytest.mark.parametrize("asynchronous", [False, True])
def test_poll_pruned_results_preserves_identity_without_resubmitting(asynchronous):
    errors = importlib.import_module("openmis.errors")
    helpers = importlib.import_module("openmis.helpers")
    value = dict(
        accepted(),
        state="completed",
        result_pruned=True,
        result_identity={"kind": "entity", "id": "retained"},
    )
    transport, seen = peer([(200, value)])
    if asynchronous:

        async def run():
            async with AsyncClient(
                "https://fixture.invalid/api/v1/", transport=transport
            ) as client:
                await helpers.wait_operation_async(client, "operation-1", timeout=1)

        def execute():
            return asyncio.run(run())
    else:

        def execute():
            with Client("https://fixture.invalid/api/v1/", transport=transport) as client:
                helpers.wait_operation(client, "operation-1", timeout=1)

    with pytest.raises(errors.ResultPruned) as caught:
        execute()
    assert caught.value.identity.id == "retained"
    assert len(seen) == 1 and seen[0].method == "GET"


@pytest.mark.parametrize("asynchronous", [False, True])
def test_poll_deadline_never_cancels_or_creates_a_mutation(asynchronous):
    helpers = importlib.import_module("openmis.helpers")
    errors = importlib.import_module("openmis.errors")
    transport, seen = peer([(200, accepted()) for _ in range(10)])
    options = ClientOptions(max_retries=0)
    if asynchronous:

        async def run():
            async with AsyncClient(
                "https://fixture.invalid/api/v1/", options=options, transport=transport
            ) as client:
                await helpers.wait_operation_async(
                    client, "operation-1", timeout=0.02, poll_interval=0.1
                )

        def execute():
            return asyncio.run(run())
    else:

        def execute():
            with Client(
                "https://fixture.invalid/api/v1/", options=options, transport=transport
            ) as client:
                helpers.wait_operation(client, "operation-1", timeout=0.02, poll_interval=0.1)

    with pytest.raises(errors.RequestTimeout):
        execute()
    assert seen and all(request.method == "GET" for request in seen)


@pytest.mark.parametrize("asynchronous", [False, True])
def test_pagination_is_lazy_bounded_and_rejects_repeated_cursors(asynchronous):
    helpers = importlib.import_module("openmis.helpers")
    errors = importlib.import_module("openmis.errors")
    seen = []

    def fetch(cursor, limit):
        seen.append((cursor, limit))
        return m.GroupPage(
            items=[m.Group(id="group", code="code", revision="rev")],
            page=m.PageInfo(next_cursor="same", has_more=True),
        )

    if asynchronous:

        async def fetch_async(cursor, limit):
            return fetch(cursor, limit)

        async def run():
            items = helpers.iterate_all_async(fetch_async, page_size=1, max_pages=3)
            assert not seen
            assert (await anext(items)).id == "group"
            with pytest.raises(errors.ProtocolError):
                await anext(items)

        asyncio.run(run())
    else:
        items = helpers.iterate_all(fetch, page_size=1, max_pages=3)
        assert not seen
        assert next(items).id == "group"
        with pytest.raises(errors.ProtocolError):
            next(items)
    assert seen == [(None, 1), ("same", 1)]


def test_filter_builder_preserves_typed_values_and_enforces_depth():
    helpers = importlib.import_module("openmis.helpers")
    errors = importlib.import_module("openmis.errors")
    predicate = helpers.predicate(
        "property:SCORE",
        "eq",
        value=m.ScalarValueVariant3(kind="integer", value="9007199254740993"),
    )
    # The helper returns the contract's typed union and validates every composition.
    value = helpers.all_of(predicate, helpers.is_null("property:OPTIONAL"))
    for _ in range(5):
        value = helpers.negate(value)
    with pytest.raises(errors.ProtocolError):
        helpers.negate(helpers.negate(value))
