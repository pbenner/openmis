"""Public sync/async client contracts, independently driven by the OpenAPI catalog."""

import asyncio
import importlib
import inspect
import json
from pathlib import Path

import httpx
import pytest

CONTRACT = json.loads(
    (Path(__file__).parents[3] / "specs/001-openmis-foundation/contracts/openapi.json").read_text()
)
OPERATIONS = {
    operation["operationId"]: operation
    for path in CONTRACT["paths"].values()
    for operation in path.values()
    if isinstance(operation, dict) and "operationId" in operation
}


@pytest.fixture
def sdk():
    module = importlib.import_module("openmis")
    for name in ("Client", "AsyncClient", "ClientOptions"):
        assert hasattr(module, name), f"The public SDK does not implement {name}"
    return module


@pytest.mark.parametrize("surface", ["Client", "AsyncClient"])
@pytest.mark.parametrize("operation", sorted(OPERATIONS))
def test_complete_typed_method_signatures(sdk, surface, operation):
    method = getattr(getattr(sdk, surface), operation, None)
    assert callable(method), f"Missing {surface}.{operation}"
    assert inspect.iscoroutinefunction(method) is (surface == "AsyncClient")
    signature = inspect.signature(method)
    assert signature.return_annotation is not inspect.Signature.empty
    for item in OPERATIONS[operation].get("parameters", []):
        if "$ref" in item:
            item = CONTRACT["components"]["parameters"][item["$ref"].rsplit("/", 1)[-1]]
        if item["in"] == "path" or item.get("required"):
            name = {
                "Idempotency-Key": "idempotency_key",
                "If-Match": "if_match",
                "Content-Length": "length",
                "X-Chunk-SHA256": "sha256",
            }.get(item["name"], item["name"])
            parameter = signature.parameters.get(name)
            assert parameter is not None, f"{operation} omits required {name}"
            assert parameter.default is inspect.Signature.empty
            assert parameter.annotation is not inspect.Signature.empty
    if "requestBody" in OPERATIONS[operation]:
        assert "body" in signature.parameters
        assert signature.parameters["body"].annotation is not inspect.Signature.empty


def problem(status, retryable=False):
    return {
        "type": "https://example.invalid/problem",
        "title": "Rejected",
        "status": status,
        "detail": "Controlled rejection",
        "code": "fixture_problem",
        "trace_id": "trace-1",
        "field_errors": [
            {"path": "/properties/SCORE", "code": "invalid", "message": "Use a valid value"}
        ],
        "operation_id": "operation-1",
        "retryable": retryable,
    }


def accepted():
    return {
        "id": "operation-1",
        "revision": "revision-1",
        "operation_id": "update_entity",
        "state": "accepted",
        "accepted_at": "2026-12-30T00:00:00Z",
        "updated_at": "2026-12-30T00:00:00Z",
        "cancellable": True,
    }


def peer(responses):
    seen = []

    def handle(request):
        if request.url.path == "/api/v1/capabilities":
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
                    "property_kinds": ["integer", "text"],
                    "operations": list(OPERATIONS),
                    "features": [],
                    "search_index_state": "ready",
                    "model_revision": "model-1",
                    "max_page_size": 200,
                    "transfer_chunk_bytes": 8388608,
                },
            )
        seen.append(request)
        assert responses, "The SDK exceeded the scripted request budget"
        response = responses.pop(0)
        if isinstance(response, Exception):
            raise response
        status, body = response
        return httpx.Response(
            status,
            json=body,
            headers={
                "Content-Type": "application/problem+json" if status >= 400 else "application/json"
            },
        )

    return httpx.MockTransport(handle), seen


def invoke(
    sdk,
    surface,
    transport,
    method,
    *args,
    retries=0,
    endpoint="https://fixture.invalid/api/v1/",
    **kwargs,
):
    options = sdk.ClientOptions(max_retries=retries, retry_delay=0)
    if surface == "Client":
        with sdk.Client(endpoint, options=options, transport=transport) as client:
            return getattr(client, method)(*args, **kwargs)

    async def run():
        async with sdk.AsyncClient(endpoint, options=options, transport=transport) as client:
            return await getattr(client, method)(*args, **kwargs)

    return asyncio.run(run())


@pytest.mark.parametrize("surface", ["Client", "AsyncClient"])
def test_lost_reply_preserves_precise_intent_key_and_precondition(sdk, surface):
    models = importlib.import_module("openmis.models")
    original = {
        "description": None,
        "properties": {
            "SCORE": {"kind": "integer", "value": "9007199254740993"},
            "NOTES": {"kind": "text", "value": ""},
        },
    }
    body = models.UpdateEntityRequest.from_json(json.dumps(original))
    transport, seen = peer([httpx.ReadError("Lost response"), (202, accepted())])
    value = invoke(
        sdk,
        surface,
        transport,
        "update_entity",
        "objects",
        "record/測定?x=y",
        body,
        idempotency_key="retained-key-0001",
        if_match='"revision-1"',
        retries=1,
    )
    assert value.id == "operation-1" and len(seen) == 2
    for request in seen:
        assert request.method == "PATCH"
        assert (
            request.url.raw_path == b"/api/v1/entities/objects/record%2F%E6%B8%AC%E5%AE%9A%3Fx%3Dy"
        )
        assert request.headers["idempotency-key"] == "retained-key-0001"
        assert request.headers["if-match"] == '"revision-1"'
        assert json.loads(request.content) == original
    assert seen[0].content == seen[1].content


@pytest.mark.parametrize("surface", ["Client", "AsyncClient"])
def test_typed_query_filters_use_contract_json_and_preserve_other_parameters(sdk, surface):
    models = importlib.import_module("openmis.models")
    helpers = importlib.import_module("openmis.helpers")
    condition = helpers.all_of(
        helpers.predicate(
            "id", "eq", value=models.ScalarValueVariant1(kind="text", value="Größe + /?")
        ),
        helpers.predicate(
            "property:SCORE",
            "eq",
            value=models.ScalarValueVariant3(kind="integer", value="9007199254740993"),
        ),
    )
    transport, seen = peer([(200, {"items": [], "page": {"next_cursor": None, "has_more": False}})])
    result = invoke(
        sdk,
        surface,
        transport,
        "list_entities",
        "objects",
        filters=condition,
        limit=2,
        cursor="cursor+one/?",
        query="Größe +/?",
    )
    assert result.items == [] and len(seen) == 1
    request = seen[0]
    assert request.method == "GET" and request.content == b""
    assert dict(request.url.params) == {
        "limit": "2",
        "cursor": "cursor+one/?",
        "query": "Größe +/?",
        "filters": request.url.params["filters"],
    }
    assert json.loads(request.url.params["filters"]) == {
        "kind": "all",
        "filters": [
            {
                "kind": "predicate",
                "field": "id",
                "operator": "eq",
                "value": {"kind": "text", "value": "Größe + /?"},
            },
            {
                "kind": "predicate",
                "field": "property:SCORE",
                "operator": "eq",
                "value": {"kind": "integer", "value": "9007199254740993"},
            },
        ],
    }


PROBLEM_STATUS = CONTRACT["components"]["schemas"]["Problem"]["properties"]["status"]
NEGATIVE_STATUSES = sorted(
    {
        int(status)
        for operation in OPERATIONS.values()
        for status in operation["responses"]
        if status.isdecimal() and int(status) >= 400
    }
    | set(range(PROBLEM_STATUS["minimum"], PROBLEM_STATUS["maximum"] + 1))
)


@pytest.mark.parametrize("surface", ["Client", "AsyncClient"])
@pytest.mark.parametrize("status", NEGATIVE_STATUSES)
def test_declared_negative_responses_preserve_typed_problems(sdk, surface, status):
    errors = importlib.import_module("openmis.errors")
    transport, seen = peer([(status, problem(status))])
    with pytest.raises(errors.ApiError) as caught:
        invoke(sdk, surface, transport, "get_entity", "objects", "record-1", retries=2)
    assert caught.value.problem.status == status
    assert caught.value.problem.code == "fixture_problem"
    assert caught.value.problem.trace_id == "trace-1"
    assert caught.value.problem.operation_id == "operation-1"
    assert len(caught.value.problem.field_errors) == 1 and len(seen) == 1


@pytest.mark.parametrize("surface", ["Client", "AsyncClient"])
def test_retry_budget_and_endpoint_isolation(sdk, surface):
    errors = importlib.import_module("openmis.errors")
    first, a = peer([(503, problem(503, True))] * 3)
    second, b = peer([(200, {"status": "ok", "version": "second"})])
    with pytest.raises(errors.ApiError):
        invoke(
            sdk, surface, first, "get_health", retries=2, endpoint="https://first.invalid/api/v1/"
        )
    result = invoke(sdk, surface, second, "get_health", endpoint="https://second.invalid/api/v1/")
    assert result.version == "second" and len(a) == 3 and len(b) == 1
    assert {r.url.host for r in a} == {"first.invalid"}
    assert {r.url.host for r in b} == {"second.invalid"}


@pytest.mark.parametrize("surface", ["Client", "AsyncClient"])
def test_pruned_receipt_and_unknown_variants_do_not_repeat_work(sdk, surface):
    errors = importlib.import_module("openmis.errors")
    pruned = dict(
        accepted(),
        state="completed",
        result_pruned=True,
        result_identity={"kind": "entity", "id": "stable-result"},
    )
    transport, seen = peer([(200, pruned)])
    result = invoke(sdk, surface, transport, "get_operation", "operation-1")
    assert result.result_pruned is True and result.result_identity.id == "stable-result"
    assert len(seen) == 1
    transport, seen = peer([(200, dict(accepted(), state="future-state"))])
    with pytest.raises(errors.UnsupportedVariant):
        invoke(sdk, surface, transport, "get_operation", "operation-1")
    assert len(seen) == 1


@pytest.mark.parametrize("surface", ["Client", "AsyncClient"])
def test_timeout_is_distinct_and_never_resubmits_or_cancels(sdk, surface):
    errors = importlib.import_module("openmis.errors")
    transport, seen = peer([httpx.ReadTimeout("Controlled timeout")])
    with pytest.raises(errors.RequestTimeout):
        invoke(sdk, surface, transport, "get_operation", "operation-1")
    assert len(seen) == 1 and seen[0].method == "GET"


@pytest.mark.parametrize("surface", ["Client", "AsyncClient"])
def test_renegotiation_clears_previously_advertised_operations(sdk, surface):
    errors = importlib.import_module("openmis.errors")
    transport, seen = peer([])
    original = transport.handler
    incompatible = False

    def handler(request):
        response = original(request)
        if incompatible:
            value = response.json()
            value["api_version"] = "999"
            return httpx.Response(200, json=value)
        return response

    transport = httpx.MockTransport(handler)
    if surface == "Client":
        with sdk.Client("https://fixture.invalid/api/v1/", transport=transport) as client:
            client.negotiate()
            incompatible = True
            with pytest.raises(errors.UnsupportedVersion):
                client.get_capabilities()
            with pytest.raises(errors.UnsupportedVersion):
                client.get_entity("objects", "record")
    else:

        async def run():
            nonlocal incompatible
            async with sdk.AsyncClient(
                "https://fixture.invalid/api/v1/", transport=transport
            ) as client:
                await client.negotiate()
                incompatible = True
                with pytest.raises(errors.UnsupportedVersion):
                    await client.get_capabilities()
                with pytest.raises(errors.UnsupportedVersion):
                    await client.get_entity("objects", "record")

        asyncio.run(run())
    assert seen == []


@pytest.mark.parametrize("surface", ["Client", "AsyncClient"])
@pytest.mark.parametrize("declared", [False, True])
def test_collection_reads_stop_at_response_budget(sdk, surface, declared):
    from openmis.errors import ResponseTooLarge

    capabilities, _ = peer([])
    seen = []

    def handler(request):
        if request.url.path.endswith("/capabilities"):
            return capabilities.handler(request)
        seen.append(request.url.path)
        headers = {"content-type": "application/json"}
        if declared:
            headers["content-length"] = "65536"
        return httpx.Response(200, headers=headers, stream=httpx.ByteStream(b" " * 65536))

    endpoint = "https://fixture.invalid/api/v1/"
    options = sdk.ClientOptions(max_response_bytes=8192)
    transport = httpx.MockTransport(handler)

    async def run():
        async with sdk.AsyncClient(endpoint, options=options, transport=transport) as client:
            await client.get_entity("collections", "measurement")

    with pytest.raises(ResponseTooLarge):
        if surface == "Client":
            with sdk.Client(endpoint, options=options, transport=transport) as client:
                client.get_entity("collections", "measurement")
        else:
            asyncio.run(run())
    assert seen == ["/api/v1/entities/collections/measurement"]


@pytest.mark.parametrize("surface", ["Client", "AsyncClient"])
def test_streamed_body_failure_retries_identical_read(sdk, surface):
    class BrokenSync(httpx.SyncByteStream):
        def __iter__(self):
            yield b'{"status":'
            raise httpx.ReadError("Controlled truncated body")

    class BrokenAsync(httpx.AsyncByteStream):
        async def __aiter__(self):
            yield b'{"status":'
            raise httpx.ReadError("Controlled truncated body")

    seen = []

    def handler(request):
        seen.append(request)
        if len(seen) == 1:
            return httpx.Response(
                200,
                headers={"content-type": "application/json"},
                stream=BrokenSync() if surface == "Client" else BrokenAsync(),
            )
        return httpx.Response(200, json={"status": "ok", "version": "recovered"})

    result = invoke(sdk, surface, httpx.MockTransport(handler), "get_health", retries=1)
    assert result.version == "recovered"
    assert len(seen) == 2 and seen[0].url == seen[1].url


@pytest.mark.parametrize("surface", ["Client", "AsyncClient"])
@pytest.mark.parametrize(
    "endpoint",
    [
        "relative",
        "https://secret:token@fixture.invalid/api/v1/",
        "https://fixture.invalid/api/v1/?secret=token",
        "http://example.org/api/v1/",
    ],
)
def test_configuration_rejects_implicit_or_unsafe_endpoint_without_echoing_secrets(
    sdk, surface, endpoint
):
    errors = importlib.import_module("openmis.errors")
    with pytest.raises(errors.ConfigurationError) as caught:
        getattr(sdk, surface)(endpoint)
    assert "secret" not in str(caught.value) and "token" not in str(caught.value)


def test_async_page_executor_preserves_validation_and_keeps_credentials_local(sdk):
    import multiprocessing
    from concurrent.futures import ProcessPoolExecutor

    models = importlib.import_module("openmis.models")
    errors = importlib.import_module("openmis.errors")
    body = {"items": [], "page": {"next_cursor": None, "has_more": False, "index_status": "ready"}}
    invalid = {**body, "items": [{}]}
    transport, seen = peer([(200, body), (200, invalid), (403, problem(403))])
    submissions = []

    class Pages(ProcessPoolExecutor):
        def submit(self, fn, *args, **kwargs):
            submissions.append((args, kwargs))
            return super().submit(fn, *args, **kwargs)

    async def run(pool):
        async with sdk.AsyncClient(
            "https://fixture.invalid/api/v1/",
            transport=transport,
            options=sdk.ClientOptions(bearer_token="private-session"),
            page_executor=pool,
        ) as client:
            page = await client.list_entities("objects")
            assert page == models.EntityPage.from_json(json.dumps(body))
            with pytest.raises(errors.ProtocolError) as remote:
                await client.list_entities("objects")
            with pytest.raises(errors.ProtocolError) as local:
                models.EntityPage.from_json(json.dumps(invalid))
            assert str(remote.value) == str(local.value)
            with pytest.raises(errors.ApiError):
                await client.list_entities("objects")

    with Pages(max_workers=1, mp_context=multiprocessing.get_context("spawn")) as pool:
        asyncio.run(run(pool))
    assert len(submissions) == 2
    for (args, kwargs), expected in zip(submissions, (body, invalid), strict=True):
        assert not kwargs
        schema, payload = args
        assert schema == models.EntityPage._schema_ref
        assert json.loads(payload) == expected
    assert all(request.headers["authorization"] == "Bearer private-session" for request in seen)
