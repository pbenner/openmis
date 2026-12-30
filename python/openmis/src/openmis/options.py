"""Explicit, independent client configuration."""

from dataclasses import dataclass, field


@dataclass(frozen=True, kw_only=True)
class ClientOptions:
    bearer_token: str | None = field(default=None, repr=False)
    allow_loopback_http: bool = False
    timeout: float = 30.0
    retry_budget: float = 60.0
    max_retries: int = 2
    retry_delay: float = 0.1
    max_response_bytes: int = 64 * 1024 * 1024
