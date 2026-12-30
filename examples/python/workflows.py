"""Run typed public API workflows; see examples/README.md for invocation and inputs."""

from __future__ import annotations

import argparse
import asyncio
from pathlib import Path

from asynchronous import run as run_async
from openmis import AsyncClient, Client, ClientOptions
from openmis.errors import Error
from synchronous import run as run_sync


def arguments() -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--endpoint", required=True, help="Explicit URL ending in /api/v1/")
    parser.add_argument("--token-file", type=Path, required=True)
    parser.add_argument("--mode", choices=("sync", "async"), default="sync")
    parser.add_argument("--timeout-seconds", type=float, default=30)
    parser.add_argument("--retry-budget-seconds", type=float, default=60)
    parser.add_argument("--wait-seconds", type=float, default=600)
    parser.add_argument("--allow-loopback-http", action="store_true")
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("catalog", help="List available schema releases")
    for name in (
        "preview-model",
        "process-create",
        "review-create",
        "group-create",
        "grant-create",
        "handover-request",
    ):
        command = commands.add_parser(name)
        command.add_argument("request", type=Path, help="Typed public request JSON")
        command.add_argument(
            "--key", required=True, help="Persist and reuse for exactly this request"
        )
    for name in ("process-publish", "review-check", "apply-model"):
        command = commands.add_parser(name)
        command.add_argument("id")
        command.add_argument("request", type=Path)
        command.add_argument(
            "--revision", required=True, help="Unquoted revision the caller reviewed"
        )
        command.add_argument("--key", required=True)
    for name in ("review-export", "handover-status", "wait"):
        commands.add_parser(name).add_argument("id")
    command = commands.add_parser("files")
    command.add_argument(
        "kind", choices=("spaces", "projects", "collections", "objects", "datasets")
    )
    command.add_argument("id")
    command = commands.add_parser("download")
    command.add_argument("id")
    command.add_argument(
        "output", type=Path, help="New destination file; existing files are refused"
    )
    command = commands.add_parser("upload")
    command.add_argument("request", type=Path, help="CreateTransferRequest with exactly one file")
    command.add_argument("source", type=Path)
    command.add_argument("--key", required=True)
    command.add_argument("--finalize-key", required=True)
    return parser.parse_args()


def main() -> None:
    args = arguments()
    if not 0 < args.wait_seconds <= 86400:
        raise ValueError("wait-seconds must be within (0, 86400]")
    options = ClientOptions(
        bearer_token=args.token_file.read_text(encoding="utf-8").strip(),
        timeout=args.timeout_seconds,
        retry_budget=args.retry_budget_seconds,
        allow_loopback_http=args.allow_loopback_http,
    )
    if args.mode == "sync":
        with Client(args.endpoint, options=options) as client:
            run_sync(client, args)
    else:
        asyncio.run(asynchronous(args, options))


async def asynchronous(args: argparse.Namespace, options: ClientOptions) -> None:
    async with AsyncClient(args.endpoint, options=options) as client:
        await run_async(client, args)


if __name__ == "__main__":
    try:
        main()
    except (Error, OSError, ValueError) as error:
        raise SystemExit(str(error)) from None
