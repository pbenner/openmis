"""Bounded conveniences built solely on public operations and contract values."""

from __future__ import annotations

import asyncio
import time
from collections.abc import AsyncIterator, Awaitable, Callable, Iterator, Sequence
from typing import TYPE_CHECKING, Literal, Protocol, TypeVar, cast

from . import models as m
from ._model import UNSET, UnsetType, encode
from .errors import (
    ApiError,
    ConfigurationError,
    OperationCancelled,
    ProtocolError,
    RequestTimeout,
    ResultPruned,
)

if TYPE_CHECKING:
    from ._async import AsyncTransport
    from ._sync import SyncTransport

T = TypeVar("T")
T_co = TypeVar("T_co", covariant=True)


class Page(Protocol[T_co]):
    @property
    def items(self) -> Sequence[T_co]: ...
    @property
    def page(self) -> m.PageInfo: ...


FilterOperator = Literal[
    "eq", "ne", "in", "lt", "lte", "gt", "gte", "contains", "starts_with", "is_set", "is_null"
]


def _filter(value: m.FilterExpression) -> m.FilterExpression:
    encode("openapi.json#/components/schemas/FilterExpression", value)
    return value


def predicate(
    field: str,
    operator: FilterOperator,
    *,
    value: m.PropertyValue | UnsetType = UNSET,
    values: list[m.PropertyValue] | UnsetType = UNSET,
) -> m.FilterExpression:
    return _filter(
        m.TypedFilter(kind="predicate", field=field, operator=operator, value=value, values=values)
    )


def is_null(field: str) -> m.FilterExpression:
    return predicate(field, "is_null")


def is_set(field: str) -> m.FilterExpression:
    return predicate(field, "is_set")


def all_of(*filters: m.FilterExpression) -> m.FilterExpression:
    return _filter(m.FilterExpressionVariant2(kind="all", filters=list(filters)))


def any_of(*filters: m.FilterExpression) -> m.FilterExpression:
    return _filter(m.FilterExpressionVariant2(kind="any", filters=list(filters)))


def negate(value: m.FilterExpression) -> m.FilterExpression:
    return _filter(m.FilterExpressionVariant3(kind="not", filter=value))


class _Pagination:
    def __init__(self, page_size: int, max_pages: int) -> None:
        if not 1 <= page_size <= 200 or not 1 <= max_pages <= 100000:
            raise ConfigurationError("Invalid pagination limits")
        self.size, self.remaining = page_size, max_pages
        self.cursor: str | None = None
        self.seen: set[str] = set()
        self.generation: str | UnsetType = UNSET
        self.started = False
        self.done = False

    def before(self) -> None:
        if self.remaining == 0:
            raise ProtocolError("Pagination page budget")
        self.remaining -= 1

    def accept(self, result: Page[T]) -> None:
        page = result.page
        if len(result.items) > self.size or (
            page.index_status is not UNSET and page.index_status != "ready"
        ):
            raise ProtocolError("PageInfo")
        if self.started and page.index_generation != self.generation:
            raise ProtocolError("PageInfo index generation")
        self.started, self.generation = True, page.index_generation
        cursor = page.next_cursor
        if page.has_more:
            if not cursor or cursor in self.seen:
                raise ProtocolError("PageInfo cursor")
            self.seen.add(cursor)
            self.cursor = cursor
        else:
            if cursor is not None:
                raise ProtocolError("PageInfo cursor")
            self.done = True


def iterate_all(
    fetch: Callable[[str | None, int], Page[T]], *, page_size: int = 200, max_pages: int = 1000
) -> Iterator[T]:
    state = _Pagination(page_size, max_pages)
    while not state.done:
        state.before()
        result = fetch(state.cursor, state.size)
        state.accept(result)
        yield from result.items


async def iterate_all_async(
    fetch: Callable[[str | None, int], Awaitable[Page[T]]],
    *,
    page_size: int = 200,
    max_pages: int = 1000,
) -> AsyncIterator[T]:
    state = _Pagination(page_size, max_pages)
    while not state.done:
        state.before()
        result = await fetch(state.cursor, state.size)
        state.accept(result)
        for item in result.items:
            yield item


def _result(operation: m.Operation) -> m.OperationResult | None:
    if operation.state == "completed":
        if operation.result_pruned is True and isinstance(
            operation.result_identity, m.OperationResultIdentity
        ):
            raise ResultPruned(operation.result_identity)
        if operation.result is UNSET:
            raise ProtocolError("Operation result")
        return operation.result
    if operation.state == "failed":
        if not isinstance(operation.error, m.Problem):
            raise ProtocolError("Operation error")
        raise ApiError(operation.error)
    if operation.state == "cancelled":
        raise OperationCancelled(operation.id)
    return None


def _deadline(timeout: float, poll_interval: float) -> float:
    if not 0 < timeout <= 86400 or not 0 < poll_interval <= 86400:
        raise ConfigurationError("Invalid polling limits")
    return time.monotonic() + timeout


def wait_operation(
    client: SyncTransport, operation_id: str, *, timeout: float = 60.0, poll_interval: float = 0.1
) -> m.OperationResult:
    deadline = _deadline(timeout, poll_interval)
    while time.monotonic() < deadline:
        operation = cast(
            m.Operation,
            client._invoke(
                "get_operation",
                {"operation_id": operation_id},
                {},
                {},
                None,
                None,
                _deadline=deadline,
            ),
        )
        result = _result(operation)
        if result is not None:
            return result
        time.sleep(min(poll_interval, max(0, deadline - time.monotonic())))
    raise RequestTimeout("get_operation")


async def wait_operation_async(
    client: AsyncTransport, operation_id: str, *, timeout: float = 60.0, poll_interval: float = 0.1
) -> m.OperationResult:
    deadline = _deadline(timeout, poll_interval)
    try:
        async with asyncio.timeout(timeout):
            while time.monotonic() < deadline:
                operation = cast(
                    m.Operation,
                    await client._invoke(
                        "get_operation",
                        {"operation_id": operation_id},
                        {},
                        {},
                        None,
                        None,
                        _deadline=deadline,
                    ),
                )
                result = _result(operation)
                if result is not None:
                    return result
                await asyncio.sleep(min(poll_interval, max(0, deadline - time.monotonic())))
    except TimeoutError:
        raise RequestTimeout("get_operation") from None
    raise RequestTimeout("get_operation")
