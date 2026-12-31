"""Typed errors with safe messages; full server problem details remain inspectable."""

from __future__ import annotations

from typing import TYPE_CHECKING

if TYPE_CHECKING:
    from .models import OperationResultIdentity, Problem


class Error(Exception):
    """Base class for public SDK errors."""


class ConfigurationError(Error, ValueError):
    pass


class ProtocolError(Error, ValueError):
    def __init__(self, schema: str, path: str = "") -> None:
        self.schema, self.path = schema, path
        super().__init__(f"Invalid response for {schema} at {path}")

    def __reduce__(self) -> tuple[type[ProtocolError], tuple[str, str]]:
        return type(self), (self.schema, self.path)


class UnsupportedVariant(ProtocolError):
    pass


class UnsupportedVersion(Error):
    pass


class UnsupportedOperation(Error):
    pass


class TransportError(Error):
    def __init__(self, operation: str) -> None:
        self.operation = operation
        super().__init__(f"Transport failed for {operation}")


class RequestTimeout(TransportError):
    pass


class ResponseTooLarge(ProtocolError):
    pass


class ApiError(Error):
    def __init__(self, problem: Problem) -> None:
        self.problem = problem
        super().__init__(
            f"API request rejected ({problem.status}, {problem.code}; trace {problem.trace_id})"
        )


class ResultPruned(Error):
    def __init__(self, identity: OperationResultIdentity) -> None:
        self.identity = identity
        super().__init__("Completed result was pruned; retained identity is available")


class OperationCancelled(Error):
    def __init__(self, operation_id: str) -> None:
        self.operation_id = operation_id
        super().__init__("Operation was cancelled")


class ChecksumMismatch(Error):
    def __init__(self, file_key: str, index: int | None) -> None:
        self.file_key, self.index = file_key, index
        super().__init__("Local data differs from the declared file or received chunk")


class TransferUnavailable(Error):
    def __init__(self, state: str) -> None:
        self.state = state
        super().__init__("Transfer does not accept uploads in its current state")
