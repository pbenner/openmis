"""Asynchronous public workflow calls. No database or native-service access."""

from __future__ import annotations

import argparse
import asyncio
import sys

from common import AsyncFileReader, request_text, upload_manifest
from openmis import AsyncClient
from openmis import models as m
from openmis.helpers import iterate_all_async, wait_operation_async
from openmis.transfers import AsyncUploadFile, TransferOptions, upload_files_async


async def run(client: AsyncClient, args: argparse.Namespace) -> None:
    operation: m.Operation
    command = args.command
    if command == "catalog":
        async for entry in iterate_all_async(
            lambda cursor, limit: client.list_schema_catalog(cursor=cursor, limit=limit)
        ):
            print(entry.to_json())
        return
    if command == "files":
        async for entity_file in iterate_all_async(
            lambda cursor, limit: client.list_entity_files(
                args.kind, args.id, cursor=cursor, limit=limit
            )
        ):
            print(entity_file.to_json())
        return
    if command == "download":
        with args.output.open("xb") as output:
            async with await client.download_entity_file(args.id) as stream:
                async for chunk in stream.aiter_bytes():
                    await asyncio.to_thread(output.write, chunk)
        return
    if command == "upload":
        request, file = upload_manifest(args.request, args.source)
        with args.source.open("rb") as source:
            transfer = await upload_files_async(
                client,
                request.target,
                [
                    AsyncUploadFile(
                        file.file_key,
                        file.logical_path,
                        int(file.size_bytes),
                        AsyncFileReader(source),
                    )
                ],
                create_key=args.key,
                finalize_key=args.finalize_key,
                options=TransferOptions(timeout=args.wait_seconds),
            )
        print(transfer.to_json())
        return
    if command == "review-export":
        print((await client.export_schema_review_package(args.id)).to_json())
        return
    if command == "handover-status":
        print((await client.get_handover(args.id)).to_json())
        return
    if command == "wait":
        print((await wait_operation_async(client, args.id, timeout=args.wait_seconds)).to_json())
        return
    if command == "preview-model":
        operation = await client.preview_model(
            m.PreviewModelRequest.from_json(request_text(args.request)), idempotency_key=args.key
        )
    elif command == "apply-model":
        operation = await client.apply_model_preview(
            args.id,
            m.ApplyModelPreviewRequest.from_json(request_text(args.request)),
            idempotency_key=args.key,
            if_match=f'"{args.revision}"',
        )
    elif command == "process-create":
        operation = await client.create_process(
            m.ProcessDraftRequest.from_json(request_text(args.request)), idempotency_key=args.key
        )
    elif command == "process-publish":
        operation = await client.publish_process(
            args.id,
            m.PublishProcessRequest.from_json(request_text(args.request)),
            idempotency_key=args.key,
            if_match=f'"{args.revision}"',
        )
    elif command == "review-create":
        operation = await client.create_schema_proposal(
            m.SchemaProposalDraftRequest.from_json(request_text(args.request)),
            idempotency_key=args.key,
        )
    elif command == "review-check":
        operation = await client.check_schema_proposal_review(
            args.id,
            m.CheckSchemaReviewRequest.from_json(request_text(args.request)),
            idempotency_key=args.key,
            if_match=f'"{args.revision}"',
        )
    elif command == "group-create":
        operation = await client.create_group(
            m.GroupRequest.from_json(request_text(args.request)), idempotency_key=args.key
        )
    elif command == "grant-create":
        operation = await client.create_grant(
            m.CreateGrantRequest.from_json(request_text(args.request)), idempotency_key=args.key
        )
    elif command == "handover-request":
        operation = await client.create_handover(
            m.CreateHandoverRequest.from_json(request_text(args.request)), idempotency_key=args.key
        )
    else:
        raise ValueError("Unknown workflow command")
    # Persist this receipt before waiting; a timeout never means cancellation.
    print(f"Accepted operation: {operation.id}", file=sys.stderr, flush=True)
    print((await wait_operation_async(client, operation.id, timeout=args.wait_seconds)).to_json())
